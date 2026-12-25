//! Code highlighting with CSS classes (`s-…`), so one render serves both themes.

use comrak::adapters::{SyntaxHighlightMeta, SyntaxHighlighterAdapter};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Write};
use std::sync::{LazyLock, Mutex};
use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// Loads the syntax definitions ahead of the first page view.
pub fn warm_up() {
    LazyLock::force(&SYNTAXES);
}

const CACHE_MAX: usize = 2000;

#[derive(Default)]
pub struct Highlighter {
    cache: Mutex<HashMap<(String, String), String>>,
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let _ = comrak::html::escape(&mut out, s);
    out
}

fn highlight(lang: &str, code: &str) -> String {
    // ```{python} / ```rust,ignore
    let token = lang
        .trim_matches(|c| c == '{' || c == '}' || c == '.')
        .split([',', ' '])
        .next()
        .unwrap_or("");
    let Some(syntax) = (!token.is_empty())
        .then(|| SYNTAXES.find_syntax_by_token(token))
        .flatten()
    else {
        return escape(code);
    };
    let mut html = ClassedHTMLGenerator::new_with_class_style(
        syntax,
        &SYNTAXES,
        ClassStyle::SpacedPrefixed { prefix: "s-" },
    );
    for line in LinesWithEndings::from(code) {
        if html.parse_html_for_line_which_includes_newline(line).is_err() {
            return escape(code);
        }
    }
    html.finalize()
}

fn open_tag(
    out: &mut dyn Write,
    tag: &str,
    attributes: BTreeMap<&str, Cow<'_, str>>,
) -> fmt::Result {
    comrak::html::write_opening_tag(out, tag, attributes)
}

impl SyntaxHighlighterAdapter for Highlighter {
    fn write_highlighted(&self, out: &mut dyn Write, h: &SyntaxHighlightMeta<'_>) -> fmt::Result {
        let key = (h.lang.to_string(), h.code.to_string());
        if let Some(hit) = self.cache.lock().unwrap().get(&key) {
            return out.write_str(hit);
        }
        let html = highlight(h.lang, h.code);
        out.write_str(&html)?;
        let mut cache = self.cache.lock().unwrap();
        if cache.len() >= CACHE_MAX {
            cache.clear();
        }
        cache.insert(key, html);
        Ok(())
    }

    fn write_pre_tag(
        &self,
        out: &mut dyn Write,
        _: &SyntaxHighlightMeta<'_>,
        attributes: BTreeMap<&str, Cow<'_, str>>,
    ) -> fmt::Result {
        open_tag(out, "pre", attributes)
    }

    fn write_code_tag(
        &self,
        out: &mut dyn Write,
        _: &SyntaxHighlightMeta<'_>,
        attributes: BTreeMap<&str, Cow<'_, str>>,
    ) -> fmt::Result {
        open_tag(out, "code", attributes)
    }
}
