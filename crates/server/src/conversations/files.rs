//! Which bytes may be attached to a message.

use bauherr_core::limits::{FILE_MAX_BYTES, TEXT_FILE_TYPES, js_trim};

use crate::attachments::image::{AttachmentType, image_type_of, refused};
use crate::error::ApiError;

const PDF_MAGIC: &[u8] = b"%PDF-";
const REFUSED_TYPE: &str = "Only images (PNG, JPEG, WebP), PDF and text files can be attached.";

fn is_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

fn sniffed(declared: &str, bytes: &[u8]) -> Option<&'static str> {
    if declared.starts_with("image/") {
        return image_type_of(bytes).map(AttachmentType::as_str);
    }
    if declared == "application/pdf" {
        return bytes.starts_with(PDF_MAGIC).then_some("application/pdf");
    }
    TEXT_FILE_TYPES
        .into_iter()
        .find(|text| *text == declared)
        .filter(|_| is_text(bytes))
}

/// The content type to store for a file sent as `declared_type` (a `Content-Type` header, parameters allowed).
/// A declared picture type is replaced by the type the bytes really have.
pub fn checked_file(declared_type: &str, bytes: &[u8]) -> Result<&'static str, ApiError> {
    if bytes.is_empty() {
        return Err(refused(
            400,
            "The request has no body: send the file as the body.",
        ));
    }
    if bytes.len() > FILE_MAX_BYTES {
        return Err(refused(413, "The file is larger than 10 MB: shrink it."));
    }
    let declared = js_trim(declared_type.split(';').next().unwrap_or(""));
    sniffed(declared, bytes).ok_or_else(|| refused(415, REFUSED_TYPE))
}
