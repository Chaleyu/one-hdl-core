//! Optional declaration and scheduling evidence from this compilation only.
use super::*;
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct Entity {
    pub library: String,
    pub file: String,
    pub name: String,
    pub formals: Vec<Formal>,
}
#[derive(Debug)]
pub struct Formal {
    pub kind: &'static str,
    pub name: String,
    pub mode: Option<String>,
    pub ty: Option<String>,
    pub default: Option<i64>,
}
#[derive(Debug)]
pub struct Schedule {
    pub module: String,
    pub entries: BTreeSet<(&'static str, String)>,
}

fn entities(xml: &str, library: &str, files: &BTreeSet<String>) -> io::Result<Vec<Entity>> {
    let options = roxmltree::ParsingOptions {
        nodes_limit: 150_000,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(xml, options)
        .map_err(|_| invalid("Invalid GHDL XML"))?;
    if !doc.root_element().has_tag_name("root") {
        return Err(invalid("Unknown GHDL XML schema"));
    }
    let mut out = vec![];
    for node in doc.descendants().filter(|n| {
        n.has_tag_name("library_unit") && n.attribute("kind") == Some("entity_declaration")
    }) {
        let raw = node.attribute("file").unwrap_or("").replace('\\', "/");
        let file = raw.strip_prefix("./").unwrap_or(&raw);
        // XML also contains std and other libraries. Never open paths from it.
        if !files.contains(file) {
            continue;
        }
        let id = node
            .attribute("identifier")
            .ok_or_else(|| invalid("Unnamed GHDL entity"))?;
        let mut formals = vec![];
        for chain in node.children().filter(|n| n.is_element()) {
            let kind = match chain.tag_name().name() {
                "generic_chain" => "generic",
                "port_chain" => "port",
                _ => continue,
            };
            for item in chain.children().filter(|n| n.has_tag_name("el")) {
                let name = item
                    .attribute("identifier")
                    .ok_or_else(|| invalid("Unnamed GHDL formal"))?;
                let child = |tag: &str| item.children().find(|n| n.has_tag_name(tag));
                let ty = child("subtype_indication").and_then(|s| {
                    s.attribute("identifier").or_else(|| {
                        s.children()
                            .find(|n| n.has_tag_name("subtype_type_mark"))?
                            .attribute("identifier")
                    })
                });
                let default = child("default_value")
                    .filter(|n| n.attribute("kind") == Some("integer_literal"))
                    .and_then(|n| n.attribute("value")?.trim().parse().ok());
                formals.push(Formal {
                    kind,
                    name: name.to_ascii_lowercase(),
                    mode: item.attribute("mode").map(str::to_ascii_lowercase),
                    ty: ty.map(str::to_ascii_lowercase),
                    default,
                });
            }
        }
        out.push(Entity {
            library: library.into(),
            file: file.into(),
            name: id.to_ascii_lowercase(),
            formals,
        });
    }
    Ok(out)
}

fn schedule(module: &str, text: &str) -> io::Result<Schedule> {
    let mut lines = text.lines();
    let title = format!("=== Generated schedule for {module} ===");
    if lines.next() != Some(title.as_str()) || !text.trim_end().ends_with("====") {
        return Err(invalid("Incomplete or mismatched BSC schedule"));
    }
    let mut entries = BTreeSet::new();
    for line in lines {
        for (prefix, kind) in [("Rule: ", "rule"), ("Method: ", "method")] {
            if let Some(name) = line.strip_prefix(prefix) {
                let name = name.trim();
                if name.is_empty() || !entries.insert((kind, name.into())) {
                    return Err(invalid("Invalid BSC schedule entry"));
                }
            }
        }
    }
    Ok(Schedule {
        module: module.into(),
        entries,
    })
}

impl Capture {
    pub(super) async fn interfaces(
        &mut self,
        program: &Path,
        dir: &Path,
        start: Instant,
    ) -> io::Result<()> {
        for (library, files) in &self.vhdl_files {
            let mut args = vec![
                "--file-to-xml".into(),
                "--std=08".into(),
                "--workdir=./.one-hdl".into(),
                "-P./.one-hdl".into(),
                PathBuf::from(format!("--work={library}")),
            ];
            args.extend(files.iter().map(|f| Path::new(".").join(f)));
            let mut result = initial_report(Tool::Ghdl, &[]);
            let limit = TIMEOUT
                .checked_sub(start.elapsed())
                .ok_or_else(|| invalid("GHDL XML timeout"))?;
            runner::execute(&mut result, program, dir, &args, limit).await?;
            if result.status != Status::Success || result.stderr.contains("error:") {
                return Err(invalid("GHDL interface export unavailable"));
            }
            let library = library.clone();
            let files = files.iter().cloned().collect();
            self.entities.extend(
                tokio::task::spawn_blocking(move || entities(&result.stdout, &library, &files))
                    .await??,
            );
        }
        Ok(())
    }
    pub(super) fn schedules(&mut self, out: &Path) -> io::Result<()> {
        let mut remaining = 4 << 20;
        let mut entries = BTreeMap::new();
        for item in fs::read_dir(out)? {
            let path = item?.path();
            if path.extension().is_some_and(|e| e == "sched") {
                let module = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| invalid("Invalid schedule filename"))?;
                let ba = path.with_extension("ba").symlink_metadata()?;
                if !ba.is_file() || ba.len() == 0 {
                    return Err(invalid("Missing BSC elaboration"));
                }
                let bytes = artifact(&path, remaining)?;
                remaining -= bytes.len() as u64;
                let text =
                    std::str::from_utf8(&bytes).map_err(|_| invalid("Non UTF-8 schedule"))?;
                entries.insert(module.to_owned(), schedule(module, text)?);
            }
        }
        self.schedules = entries.into_values().collect();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staged_entities_only() {
        let xml = r#"<root><library_unit kind="entity_declaration" file="../x.vhd" identifier="bad"/>
        <library_unit kind="entity_declaration" file="./a.vhd" identifier="A"><generic_chain>
        <el identifier="W"><default_value kind="integer_literal" value=" 7"/></el>
        </generic_chain></library_unit></root>"#;
        let files = BTreeSet::from(["a.vhd".into()]);
        let data = entities(xml, "util", &files).unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].formals[0].default, Some(7));
        assert!(entities("<other/>", "util", &files).is_err());
        assert!(entities("<root>", "util", &files).is_err());
    }
    #[test]
    fn schedule_requires_matching_module_and_unique_entries() {
        let s = "=== Generated schedule for mkA ===\nRule: run\nMethod: read\n====";
        assert_eq!(schedule("mkA", s).unwrap().entries.len(), 2);
        assert!(schedule("mkB", s).is_err());
        assert!(schedule("mkA", &s.replace("Method: read", "Rule: run")).is_err());
        assert!(schedule("mkA", s.trim_end_matches('=')).is_err());
    }
}
