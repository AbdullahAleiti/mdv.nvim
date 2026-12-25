//! Markdown -> list of independently patchable HTML blocks.

use crate::highlight::Highlighter;
use crate::links;
use comrak::nodes::{AstNode, NodeValue};
use comrak::{Arena, Options, options::Plugins};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Hash of the HTML plus an occurrence counter; unchanged blocks keep their id.
    pub id: String,
    /// 1-based source line.
    pub line: usize,
    pub html: String,
}

#[derive(Clone, Debug, Default)]
pub struct Rendered {
    pub title: Option<String>,
    pub blocks: Vec<Block>,
}

/// Cannot occur in rendered output: the parser replaces NUL in its input.
const MARK: char = '\0';

fn options() -> Options<'static> {
    let mut o = Options::default();
    o.extension.strikethrough = true;
    o.extension.table = true;
    o.extension.autolink = true;
    o.extension.tasklist = true;
    o.extension.footnotes = true;
    o.extension.alerts = true;
    o.extension.math_dollars = true;
    o.extension.math_dollars_block = true;
    o.extension.math_latex = true;
    o.extension.math_code = true;
    o.extension.header_id_prefix = Some(String::new());
    o.extension.front_matter_delimiter = Some("---".into());
    o.parse.relaxed_tasklist_matching = true;
    o.render.r#unsafe = true; // scripts are stopped by the page's CSP
    o.render.sourcepos = true;
    o.render.tasklist_classes = true;
    o
}

fn plain_text<'a>(node: &'a AstNode<'a>) -> String {
    let mut s = String::new();
    for n in node.descendants() {
        match &n.data().value {
            NodeValue::Text(t) => s.push_str(t),
            NodeValue::Code(c) => s.push_str(&c.literal),
            NodeValue::Math(m) => s.push_str(&m.literal),
            NodeValue::SoftBreak | NodeValue::LineBreak => s.push(' '),
            _ => {}
        }
    }
    s
}

/// Elements left open (+) or closed (-) by a chunk of raw HTML.
fn html_balance(html: &str) -> i32 {
    const NO_CLOSE: &[&str] = &[
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source",
        "track", "wbr", "li", "dt", "dd", "tr", "td", "th", "option",
    ];
    let mut depth = 0;
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.find("-->").map_or("", |e| &comment[e + 3..]);
            continue;
        }
        let (closing, body) = match rest.strip_prefix('/') {
            Some(b) => (true, b),
            None => (false, rest),
        };
        let name: String = body
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect::<String>()
            .to_ascii_lowercase();
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let end = body.find('>').unwrap_or(body.len());
        let self_closing = body[..end].ends_with('/');
        if !NO_CLOSE.contains(&name.as_str()) && !self_closing {
            depth += if closing { -1 } else { 1 };
        }
        rest = &body[end..];
    }
    depth
}

/// Turns comrak's `data-sourcepos="12:1-14:3"` into `data-l="<lines below block start>"`
/// on the elements the browser needs to locate, and drops it everywhere else. Offsets are
/// relative so that inserting a line above a block does not change the block's HTML.
fn relative_lines(html: &str, block_line: usize) -> String {
    const KEEP: &[&str] = &["li", "tr", "p", "pre", "blockquote"];
    const ATTR: &str = " data-sourcepos=\"";
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find(ATTR) {
        out.push_str(&rest[..i]);
        let value = &rest[i + ATTR.len()..];
        let Some(end) = value.find('"') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let tag = out.rfind('<').map(|t| {
            out[t + 1..]
                .split(|c: char| !c.is_ascii_alphanumeric())
                .next()
                .unwrap_or("")
                .to_string()
        });
        let line = value[..end].split(':').next().and_then(|l| l.parse::<usize>().ok());
        if let (Some(tag), Some(line)) = (tag, line)
            && KEEP.contains(&tag.as_str())
            && line > block_line
        {
            out.push_str(&format!(" data-l=\"{}\"", line - block_line));
        }
        rest = &value[end + 1..];
    }
    out.push_str(rest);
    out
}

pub fn render(md: &str, file_dir: &Path, cwd: Option<&Path>, hl: &Highlighter) -> Rendered {
    let arena = Arena::new();
    let options = options();
    let root = comrak::parse_document(&arena, md, &options);

    let mut title = None;
    for node in root.descendants() {
        let mut data = node.data_mut();
        match &mut data.value {
            NodeValue::Link(l) | NodeValue::Image(l) => {
                if let Some(new) = links::rewrite(&l.url, file_dir, cwd) {
                    l.url = new;
                }
            }
            NodeValue::Heading(_) if title.is_none() => {
                drop(data);
                title = Some(plain_text(node)).filter(|t| !t.trim().is_empty());
            }
            _ => {}
        }
    }

    // Raw HTML can span several markdown blocks (<details> … </details>); such a run has
    // to stay one block or the browser would close the element early.
    let nodes: Vec<_> = root.children().collect();
    let balance: Vec<i32> = nodes
        .iter()
        .map(|n| match &n.data().value {
            NodeValue::HtmlBlock(h) => html_balance(&h.literal),
            _ => 0,
        })
        .collect();
    let mut i = 0;
    let mut in_footnotes = false;
    while i < nodes.len() {
        let data = nodes[i].data();
        let line = data.sourcepos.start.line;
        let is_footnote = matches!(data.value, NodeValue::FootnoteDefinition(_));
        let hidden = matches!(data.value, NodeValue::FrontMatter(_));
        drop(data);
        if !hidden && !(is_footnote && in_footnotes) {
            let mark = NodeValue::Raw(format!("{MARK}{line}{MARK}"));
            nodes[i].insert_before(arena.alloc(AstNode::from(mark)));
        }
        in_footnotes = is_footnote;
        let mut next = i + 1;
        if balance[i] > 0 {
            let mut depth = balance[i];
            for (j, b) in balance.iter().enumerate().skip(i + 1) {
                depth += b;
                if depth <= 0 {
                    next = j + 1;
                    break;
                }
            }
        }
        i = next;
    }

    let mut html = String::with_capacity(md.len() * 2);
    let mut plugins = Plugins::default();
    plugins.render.codefence_syntax_highlighter = Some(hl);
    let _ = comrak::format_html_with_plugins(root, &options, &mut html, &plugins);

    let mut seen: HashMap<u64, usize> = HashMap::new();
    let mut blocks = Vec::new();
    let mut parts = html.split(MARK).skip(1);
    while let (Some(line), Some(body)) = (parts.next(), parts.next()) {
        let line = line.parse().unwrap_or(1);
        let html = relative_lines(body.trim_end(), line);
        let mut h = DefaultHasher::new();
        html.hash(&mut h);
        let hash = h.finish();
        let n = seen.entry(hash).or_insert(0);
        blocks.push(Block { id: format!("{hash:x}-{n}"), line, html });
        *n += 1;
    }
    Rendered { title, blocks }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(md: &str) -> Vec<Block> {
        render(md, Path::new("/nope"), None, &Highlighter::default()).blocks
    }

    #[test]
    fn ids_survive_edits_elsewhere() {
        let a = r("# T\n\nsame\n\n- x\n- y\n");
        let b = r("# T changed\n\nnew line\n\nsame\n\n- x\n- y\n");
        assert_eq!(a[1].id, b[2].id);
        assert_eq!(a[2].id, b[3].id);
        assert_eq!((a[2].line, b[3].line), (5, 7));
        assert!(b[3].html.contains("<li data-l=\"1\">"), "{}", b[3].html);
    }

    #[test]
    fn duplicate_blocks_have_distinct_ids() {
        let b = r("a\n\na\n\na\n");
        assert_eq!(b.len(), 3);
        assert_ne!(b[0].id, b[1].id);
        assert_ne!(b[1].id, b[2].id);
    }

    #[test]
    fn math_is_left_untouched() {
        let b = r("in $a_1 * b_2 * c_3$ and \\(x_1\\)\n\n$$\n\\frac{a}{b} \\\\ x_{1}^*\n\n y*z*\n$$\n\n\\[ q_1 \\]\n");
        assert_eq!(b.len(), 3, "{b:#?}");
        assert!(b[0].html.contains("<span data-math-style=\"inline\">a_1 * b_2 * c_3</span>"));
        assert!(b[0].html.contains("<span data-math-style=\"inline\">x_1</span>"));
        assert!(b[1].html.contains("\\frac{a}{b} \\\\ x_{1}^*\n\n y*z*"), "{}", b[1].html);
        assert!(b[2].html.contains("data-math-style=\"display\""));
    }

    #[test]
    fn prices_are_not_math() {
        assert!(!r("costs $5 and $6 total\n")[0].html.contains("data-math"));
    }

    #[test]
    fn heading_ids_and_title() {
        let x = render("intro\n\n# Çok *iyi* Başlık\n\n# Çok iyi Başlık\n", Path::new("/"), None, &Highlighter::default());
        assert_eq!(x.title.as_deref(), Some("Çok iyi Başlık"));
        assert!(x.blocks[1].html.contains("id=\"çok-iyi-başlık\""), "{}", x.blocks[1].html);
        assert!(x.blocks[2].html.contains("id=\"çok-iyi-başlık-1\""));
    }

    #[test]
    fn html_spanning_blocks_stays_together() {
        let b = r("a\n\n<details>\n<summary>s</summary>\n\ninside\n\n</details>\n\nb\n");
        assert_eq!(b.len(), 3, "{b:#?}");
        assert!(b[1].html.contains("inside") && b[1].html.contains("</details>"));
        assert_eq!(r("<div>\n\nnever closed\n\nb\n").len(), 3);
    }

    #[test]
    fn footnotes_are_one_block() {
        let b = r("x[^a] y[^b]\n\n[^a]: one\n\n[^b]: two\n");
        assert_eq!(b.len(), 2, "{b:#?}");
        assert!(b[1].html.starts_with("<section") && b[1].html.ends_with("</section>"));
    }

    #[test]
    fn code_is_highlighted_by_class() {
        let b = r("```rust\nfn main() {}\n```\n\n```nolang\n<b>\n```\n");
        assert!(b[0].html.contains("class=\"s-"), "{}", b[0].html);
        assert!(b[1].html.contains("&lt;b&gt;"));
    }

    #[test]
    fn front_matter_is_hidden() {
        let b = r("---\ntitle: x\n---\n\nbody\n");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].line, 5);
    }
}
