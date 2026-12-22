//! What an uploaded picture or mockup may be: types, kinds, magic bytes, refusals.

use axum::http::StatusCode;
use bauherr_core::limits::is_js_space;

use crate::error::ApiError;

pub const MOCKUP_POLICY: &str = "sandbox allow-scripts; default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; font-src data:";

const PNG: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG: [u8; 3] = [0xff, 0xd8, 0xff];
const RIFF: &[u8] = b"RIFF";
const WEBP: &[u8] = b"WEBP";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentType {
    Png,
    Jpeg,
    Webp,
    Html,
}

impl AttachmentType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Html => "text/html",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Mockup,
    Screenshot,
    Before,
    After,
}

impl AttachmentKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mockup => "mockup",
            Self::Screenshot => "screenshot",
            Self::Before => "before",
            Self::After => "after",
        }
    }
}

/// A refusal with the status the upload route answers with.
pub fn refused(status: u16, message: &str) -> ApiError {
    match status {
        400 => ApiError::Invalid(message.to_owned()),
        409 => ApiError::Stale(message.to_owned()),
        other => ApiError::Refused(
            StatusCode::from_u16(other).unwrap_or(StatusCode::BAD_REQUEST),
            message.to_owned(),
        ),
    }
}

/// The picture type the bytes start like, whatever was declared.
pub fn image_type_of(bytes: &[u8]) -> Option<AttachmentType> {
    if bytes.starts_with(&PNG) {
        Some(AttachmentType::Png)
    } else if bytes.starts_with(&JPEG) {
        Some(AttachmentType::Jpeg)
    } else if bytes.starts_with(RIFF) && bytes.get(8..12) == Some(WEBP) {
        Some(AttachmentType::Webp)
    } else {
        None
    }
}

fn is_html(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let text = text.trim_start_matches(is_js_space).to_ascii_lowercase();
    ["<!doctype html", "<html"].iter().any(|start| {
        text.strip_prefix(start)
            .and_then(|rest| rest.chars().next())
            .is_some_and(|next| next == '>' || is_js_space(next))
    })
}

/// A picture by its magic bytes, or an HTML page by its first tag.
pub fn attachment_type_of(bytes: &[u8]) -> Option<AttachmentType> {
    image_type_of(bytes).or_else(|| is_html(bytes).then_some(AttachmentType::Html))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_read_from_the_bytes() {
        let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
        webp.extend([3; 8]);
        let cases: [(&[u8], Option<AttachmentType>); 11] = [
            (
                &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1],
                Some(AttachmentType::Png),
            ),
            (&[0x89, 0x50, 0x4e, 0x47], None),
            (&[0xff, 0xd8, 0xff, 0xe0], Some(AttachmentType::Jpeg)),
            (&webp, Some(AttachmentType::Webp)),
            (b"RIFF\0\0\0\0WAVE", None),
            (b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>", None),
            (
                b"<!DOCTYPE html><title>x</title>",
                Some(AttachmentType::Html),
            ),
            (b"  \n<html lang=en>", Some(AttachmentType::Html)),
            (b"<html>", Some(AttachmentType::Html)),
            (b"<htmlx>", None),
            (&[0xff, 0xfe, b'<'], None),
        ];
        for (bytes, expected) in cases {
            assert_eq!(attachment_type_of(bytes), expected, "{bytes:?}");
        }
    }
}
