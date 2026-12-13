//! Decode generator comments without resolving paths on disk.
use lsp_types::Position;

/// Zero-based source coordinates. SpinalHDL emits no column.
#[derive(Debug, PartialEq, Eq)]
pub struct Annotation<'a> {
    pub file: &'a str,
    pub line: u32,
    pub column: Option<u32>,
}

/// Point projection for callers that only consume LSP positions.
pub fn locations(comment: &str) -> Vec<(&str, Position)> {
    annotations(comment)
        .into_iter()
        .map(|a| (a.file, Position::new(a.line, a.column.unwrap_or(0))))
        .collect()
}

fn spinal(payload: &str) -> Option<Annotation<'_>> {
    let (file, line) = payload.trim().rsplit_once(" l")?;
    let file = file.trim_end();
    if !file.ends_with(".scala") || !line.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Annotation {
        file,
        line: line.parse::<u32>().ok()?.checked_sub(1)?,
        column: None,
    })
}

/// SpinalHDL emits "// @ Counter.scala l13" when `withLineComment` is enabled.
/// CIRCT can compress repeated paths as "// Counter.scala:15:22, :17:20".
pub fn annotations(comment: &str) -> Vec<Annotation<'_>> {
    let Some(payload) = comment.strip_prefix("//") else {
        return vec![];
    };
    if let Some(annotation) = payload.trim_start().strip_prefix('@').and_then(spinal) {
        return vec![annotation];
    }
    let mut path = None;
    let mut result = vec![];
    for item in payload.split(',') {
        let Some((head, col)) = item.trim().rsplit_once(':') else {
            path = None;
            continue;
        };
        let Some((file, line)) = head.rsplit_once(':') else {
            path = None;
            continue;
        };
        if !file.is_empty() {
            path = file.ends_with(".scala").then_some(file);
        }
        let coordinate = |s: &str| s.parse::<u32>().ok()?.checked_sub(1);
        if let (Some(file), Some(line), Some(column)) = (path, coordinate(line), coordinate(col)) {
            result.push(Annotation {
                file,
                line,
                column: Some(column),
            });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spinal_line_has_no_column() {
        assert_eq!(
            annotations("// @ src/a b/Counter.scala l13\r"),
            vec![Annotation {
                file: "src/a b/Counter.scala",
                line: 12,
                column: None
            }]
        );
        assert_eq!(
            locations("// @ Top.scala l1"),
            [("Top.scala", Position::new(0, 0))]
        );
        assert_eq!(annotations("// Top.scala:1:1")[0].column, Some(0));
    }
    #[test]
    fn malformed_spinal_locations_are_ignored() {
        for comment in [
            "// Top.scala l13",
            "// @ Top.scala l0",
            "// @ Top.scala l+1",
            "// @ Top.scala l4294967296",
            "// @ Top.scala l13 extra",
            "// @ Top.v l4",
            "/* @ Top.scala l13 */",
            "// see @ Top.scala l13",
        ] {
            assert!(annotations(comment).is_empty(), "{comment}");
        }
    }
    #[test]
    fn compressed_coordinates() {
        assert_eq!(
            annotations("// @generated/Top.scala:1:3")[0].file,
            "@generated/Top.scala"
        );
        let got = locations("// a b/Foo.scala:2:7, :4:5, X.scala:0:1, bad, :6:3");
        assert_eq!(
            got,
            vec![
                ("a b/Foo.scala", Position::new(1, 6)),
                ("a b/Foo.scala", Position::new(3, 4))
            ]
        );
        assert!(locations("// Foo.scala:1:0, :99999999999:1").is_empty());
    }
}
