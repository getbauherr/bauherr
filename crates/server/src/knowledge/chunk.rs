//! Cutting a document into the pieces the index stores, and deciding which layer a path belongs to.

use bauherr_core::limits::{is_js_space, js_trim, utf16_len};

const CHUNK_CHARS: usize = 3200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub heading: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Workspace,
    Product,
}

impl Layer {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Product => "product",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub layer: Layer,
    pub logical: String,
    pub product: Option<String>,
}

fn is_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The text of a markdown heading line (`#` to `######`, a space, the text, optional closing `#`s).
fn heading_of(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches('#');
    let hashes = line.len() - rest.len();
    if !(1..=6).contains(&hashes) || !rest.starts_with(is_js_space) {
        return None;
    }
    let text = rest
        .trim_start_matches(is_js_space)
        .trim_end_matches(is_js_space)
        .trim_end_matches('#')
        .trim_end_matches(is_js_space);
    (!text.contains(is_terminator)).then_some(text)
}

fn opens_fence(line: &str) -> bool {
    let line = line.trim_start_matches(is_js_space);
    line.starts_with("```") || line.starts_with("~~~")
}

/// Splits at markdown headings (not inside code fences) and before a line that would take the piece past
/// 3200 UTF-16 units. The pieces joined give the document back.
pub fn chunk(text: &str, markdown: bool) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut heading = String::new();
    let mut current = String::new();
    let mut fence = false;
    let mut size = 0;
    let mut flush = |heading: &str, current: &mut String, size: &mut usize| {
        let piece = std::mem::take(current);
        if !js_trim(&piece).is_empty() {
            out.push(Chunk {
                heading: heading.to_owned(),
                text: piece,
            });
        }
        *size = 0;
    };
    for line in text.split_inclusive('\n') {
        if markdown && opens_fence(line) {
            fence = !fence;
        }
        let found = if markdown && !fence {
            heading_of(line)
        } else {
            None
        };
        let length = utf16_len(line);
        if found.is_some() || size + length > CHUNK_CHARS {
            flush(&heading, &mut current, &mut size);
        }
        if let Some(found) = found {
            found.clone_into(&mut heading);
        }
        current.push_str(line);
        size += length;
    }
    flush(&heading, &mut current, &mut size);
    out
}

/// Where a file of a repository sits: a Product's own docs (`repo_product` given), a Product folder of the
/// Knowledge repository, or the Workspace layer.
pub fn layer_of(path: &str, repo_product: Option<&str>) -> Placed {
    if let Some(product) = repo_product.filter(|slug| !slug.is_empty()) {
        return Placed {
            layer: Layer::Product,
            logical: format!("repo-docs/{path}"),
            product: Some(product.to_owned()),
        };
    }
    let in_product = path
        .strip_prefix("products/")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(product, logical)| !product.is_empty() && !logical.is_empty());
    match in_product {
        Some((product, logical)) => Placed {
            layer: Layer::Product,
            logical: logical.to_owned(),
            product: Some(product.to_owned()),
        },
        None => Placed {
            layer: Layer::Workspace,
            logical: path.strip_prefix("workspace/").unwrap_or(path).to_owned(),
            product: None,
        },
    }
}
