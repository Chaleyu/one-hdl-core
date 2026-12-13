//! Ordered VHDL libraries and Bluespec packages. These lists are never passed
//! to a command interpreter or compiler. Only declared sources enter the temporary directory.
use super::*;
use hdl_tools::{Unit, MAX_FILE, MAX_FILES, MAX_TOTAL};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Component, PathBuf},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Query {
    root_uri: Url,
    tool: Tool,
    xpr: Option<PathBuf>,
}

pub(super) struct Files {
    editor: PathBuf,
    input: ProjectInput,
    sources: Vec<(Source, String)>,
}

// The closest registered root owns the file, including when lists are explicit.
pub(crate) fn select(root: &Path, roots: &[PathBuf], tool: Tool) -> io::Result<ProjectInput> {
    let (name, language) = match tool {
        Tool::Ghdl => ("vhdl.f", "vhdl"),
        Tool::Bsc => ("bsv.f", "bsv"),
        _ => return Err(invalid("Expected ghdl or bsc")),
    };
    let nested = |path: &Path| {
        roots
            .iter()
            .any(|r| r != root && r.starts_with(root) && path.starts_with(r))
    };
    let mut input = ProjectInput {
        schema: 1,
        target: "design".into(),
        ..Default::default()
    };
    let mut paths = Vec::new();
    let list = root.join(name);
    let explicit = match list.symlink_metadata() {
        Ok(meta) if meta.is_file() => true,
        Ok(_) => return Err(invalid("Expected a regular compiler list")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if explicit {
        let mut text = String::new();
        fs::File::open(list)?
            .take(MAX_FILE as u64 + 1)
            .read_to_string(&mut text)?;
        if text.len() > MAX_FILE {
            return Err(invalid("Compiler list exceeds size limit"));
        }
        let mut library = "work";
        for line in text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            if let Some(value) = line.strip_prefix("-work ").filter(|_| tool == Tool::Ghdl) {
                library = value.trim();
                if library.len() > 128 {
                    return Err(invalid("VHDL library name too long"));
                }
            } else if let Some(value) = line.strip_prefix("-D ").filter(|_| tool == Tool::Bsc) {
                input.defines.push(value.trim().to_string());
            } else {
                let path = Path::new(line);
                if line.starts_with('-')
                    || !path
                        .components()
                        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
                    || Family::source(path) != Some(tool.family())
                {
                    return Err(invalid("Unsupported compiler list entry"));
                }
                let full = root.join(path);
                if nested(&full) || full.canonicalize()? != full {
                    return Err(invalid("Source outside compiler project or symlink"));
                }
                paths.push((full, library.to_string()));
            }
            if paths.len() + input.defines.len() > MAX_FILES {
                return Err(invalid("Compiler list too large"));
            }
        }
    } else {
        let mut todo = vec![root.to_owned()];
        let mut count = 0;
        while let Some(dir) = todo.pop() {
            for entry in fs::read_dir(dir)? {
                count += 1;
                if count > 100_000 {
                    return Err(invalid("Large workspace requires a compiler list"));
                }
                let entry = entry?;
                let file = entry.path();
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || nested(&file) {
                    continue;
                }
                let kind = entry.file_type()?;
                if kind.is_dir()
                    && !matches!(
                        name.as_ref(),
                        "target" | "build" | "out" | "obj_dir" | "node_modules" | "grammars"
                    )
                {
                    todo.push(file);
                } else if kind.is_file() && Family::source(&file) == Some(tool.family()) {
                    paths.push((file, "work".to_string()));
                    if paths.len() > MAX_FILES {
                        return Err(invalid("Too many compiler sources"));
                    }
                }
            }
        }
        paths.sort();
    }
    for (path, library) in paths {
        input.sources.push(Unit {
            path: graph::relative(root, &path),
            language: language.into(),
            origin: if explicit { name } else { "scan" }.into(),
            library,
            library_file: false,
        });
    }
    Ok(input)
}

// Vivado projects often list only the generated RTL. An explicit bsv.f
// supplies the original packages and macros when the XPR contains none.
pub(crate) fn bsv_sidecar(
    root: &Path,
    roots: &[PathBuf],
    input: &ProjectInput,
) -> io::Result<Option<ProjectInput>> {
    if root.join("bsv.f").try_exists()? && !input.sources.iter().any(|s| s.language == "bsv") {
        return select(root, roots, Tool::Bsc).map(Some);
    }
    Ok(None)
}

pub(super) fn read(
    root: &Path,
    editor: &Path,
    roots: &[PathBuf],
    tool: Tool,
    xpr: Option<PathBuf>,
) -> io::Result<Files> {
    let input = if let Some(path) = match xpr {
        Some(p) => Some(p),
        None => hdl_project::vivado::discover(root)?,
    } {
        let model = hdl_project::vivado::read(root, roots, &path, "design")?;
        if tool == Tool::Bsc {
            match bsv_sidecar(root, roots, &model)? {
                Some(mut sidecar) => {
                    sidecar.issues.extend(model.issues);
                    sidecar
                }
                None => model.for_family(tool.family()),
            }
        } else {
            model.for_family(tool.family())
        }
    } else {
        select(root, roots, tool)?
    };
    if let Some(issue) = input.issues.first() {
        return Err(invalid(issue));
    }
    let paths: Vec<PathBuf> = input
        .sources
        .iter()
        .map(|u| u.path.clone().into())
        .collect();
    let sources = hdl_tools::read_files(root, &paths)?;
    if sources.iter().zip(paths).any(|(s, p)| s.path != p) {
        return Err(invalid("Invalid compiler source"));
    }
    hdl_tools::validate(tool, &sources)?;
    Ok(Files {
        editor: editor.into(),
        input,
        sources: sources
            .into_iter()
            .map(|s| {
                let sha = format!("{:x}", Sha256::digest(&s.text));
                (s, sha)
            })
            .collect(),
    })
}

impl Files {
    pub(super) fn capture(self, live: Option<(&Project, &Backend)>) -> io::Result<Snapshot> {
        let Self {
            editor,
            mut input,
            sources,
        } = self;
        let config = graph::configuration(&input);
        let mut disk = Sha256::new();
        disk.update(&config);
        let mut current = disk.clone();
        let mut documents = vec![];
        let mut source_digests = BTreeMap::new();
        let mut open_versions = BTreeMap::new();
        let mut remaining = MAX_TOTAL;
        let vhdl = live.map(|(project, server)| (project, server.vhdl.lock().unwrap()));
        let bsv = live.map(|(_, server)| server.workspace.lock().unwrap());
        for (unit, (source, sha)) in input.sources.iter().zip(sources) {
            let uri = Url::from_file_path(editor.join(&source.path))
                .map_err(|_| invalid("Invalid file URI"))?;
            disk.update(&sha);
            let doc = if let Some(d) = vhdl
                .as_ref()
                .and_then(|(p, w)| w.docs.get(&uri).filter(|d| !p.saved_vhdl(&uri, d)))
            {
                open_versions.insert(uri.clone(), d.version());
                Text::Vhdl(d.clone())
            } else if let Some(d) = bsv.as_ref().and_then(|w| w.docs.get(&uri)) {
                open_versions.insert(uri.clone(), d.version());
                Text::Bsv(d.clone())
            } else {
                Text::Disk(source.text)
            };
            if doc.text().len() > remaining.min(MAX_FILE) {
                return Err(invalid("Project snapshot exceeds tool limits"));
            }
            remaining -= doc.text().len();
            if matches!(doc, Text::Disk(_)) {
                current.update(&sha);
            } else {
                current.update(format!("{:x}", Sha256::digest(doc.text())));
            }
            source_digests.insert(unit.path.clone(), sha);
            documents.push((uri, doc));
        }
        let identity = graph::Identity {
            config,
            source_digests,
            open_versions,
            input_digest: format!("{:x}", disk.finalize()),
            snapshot_digest: format!("{:x}", current.finalize()),
        };
        // A stable, JavaScript-safe version token, including equal-text edits.
        let rev = Sha256::digest(
            serde_json::to_vec(&(&identity.open_versions, &identity.input_digest)).unwrap(),
        );
        input.revision = u64::from_be_bytes(rev[..8].try_into().unwrap()) >> 12;
        let root_uri = Url::from_file_path(editor).map_err(|_| invalid("Invalid project URI"))?;
        Ok(Snapshot {
            documents,
            evidence: Evidence {
                root_uri,
                input,
                identity,
                default_library: "work".into(),
            },
        })
    }
}

impl Backend {
    pub(crate) async fn compiler_project(&self, q: Query) -> Result<Evidence> {
        if self.mode != Mode::Unified
            || !tools::enabled(q.tool)
            || q.tool.family() == Family::Verilog
        {
            return Err(Error::invalid_params(
                "Expected an enabled package compiler",
            ));
        }
        let _slot = tools::SLOTS
            .acquire()
            .await
            .map_err(|_| Error::internal_error())?;
        Ok(self
            .compiler_snapshot(&q.root_uri, q.tool, q.xpr)
            .await?
            .evidence)
    }

    pub(super) async fn compiler_snapshot(
        &self,
        uri: &Url,
        tool: Tool,
        xpr: Option<PathBuf>,
    ) -> Result<Snapshot> {
        let project = self.project.lock().await;
        let root = project
            .root(uri)
            .ok_or_else(|| Error::invalid_params("Unregistered root"))?;
        if tool.family() == Family::Verilog {
            return Snapshot::capture(&root, &project, &self.verilog.lock().unwrap())
                .map_err(request_error);
        }
        let editor = project.editor_root(&root).to_owned();
        let roots = project.roots.clone();
        drop(project);
        let files = tokio::task::spawn_blocking(move || read(&root, &editor, &roots, tool, xpr))
            .await
            .map_err(|_| Error::internal_error())?
            .map_err(|e| Error::invalid_params(e.to_string()))?;
        let project = self.project.lock().await;
        files.capture(Some((&project, self))).map_err(request_error)
    }
}
