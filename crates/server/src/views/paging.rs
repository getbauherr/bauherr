//! The `limit` and `cursor` query parameters of a paged list (api.md 1.4).

use axum::extract::{FromRequestParts, Query};
use axum::http::request::Parts;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::error::ApiError;

/// The largest window a caller may ask for.
pub const MAX_WINDOW: i64 = 1000;

/// The raw `?limit=&cursor=` of a paged endpoint; an extractor: a query string that does not parse (a repeated key) is `NotFound`, as a bad value is.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PageQuery {
    limit: Option<String>,
    cursor: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for PageQuery {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        Query::<Self>::from_request_parts(parts, state)
            .await
            .map(|Query(query)| query)
            .map_err(|_| ApiError::NotFound)
    }
}

/// A checked page request: `limit` rows after `cursor`, or from the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<C> {
    pub limit: i64,
    pub cursor: Option<C>,
}

impl PageQuery {
    /// An absent `limit` is `default_limit`. A `limit` that is not an integer from 1 to 1000, or a `cursor`
    /// that is not the JSON of a `C`, is `NotFound`.
    pub fn page<C: DeserializeOwned>(&self, default_limit: i64) -> Result<Page<C>, ApiError> {
        let limit = match &self.limit {
            None => default_limit,
            Some(text) => text
                .parse::<i64>()
                .ok()
                .filter(|limit| (1..=MAX_WINDOW).contains(limit))
                .ok_or(ApiError::NotFound)?,
        };
        let cursor = self
            .cursor
            .as_deref()
            .map(|text| serde_json::from_str(text).map_err(|_| ApiError::NotFound))
            .transpose()?;
        Ok(Page { limit, cursor })
    }
}

/// The cursor that continues after `items`: set only when the page is full, taken from its last item.
pub fn next_cursor<T, C>(items: &[T], limit: i64, cursor_of: impl FnOnce(&T) -> C) -> Option<C> {
    let full = usize::try_from(limit).is_ok_and(|limit| items.len() == limit);
    items.last().filter(|_| full).map(cursor_of)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn query(limit: Option<&str>, cursor: Option<&str>) -> PageQuery {
        PageQuery {
            limit: limit.map(str::to_owned),
            cursor: cursor.map(str::to_owned),
        }
    }

    #[test]
    fn the_limit_defaults_and_stays_within_one_to_a_thousand() {
        let cases = [
            (None, Some(30)),
            (Some("1"), Some(1)),
            (Some("1000"), Some(1000)),
            (Some("0"), None),
            (Some("1001"), None),
            (Some("-3"), None),
            (Some("ten"), None),
            (Some("2.5"), None),
            (Some(""), None),
        ];
        for (text, expected) in cases {
            let page = query(text, None).page::<serde_json::Value>(30);
            assert_eq!(page.ok().map(|page| page.limit), expected, "{text:?}");
        }
    }

    #[test]
    fn a_cursor_is_the_json_of_the_cursor_type_and_anything_else_is_not_found() {
        #[derive(Debug, PartialEq, Deserialize)]
        struct Cursor {
            id: i64,
        }
        let ok = query(None, Some(r#"{"id":7}"#)).page::<Cursor>(5).unwrap();
        assert_eq!(ok.cursor, Some(Cursor { id: 7 }));
        for bad in ["{", "7", r#"{"id":"x"}"#, ""] {
            let result = query(None, Some(bad)).page::<Cursor>(5);
            assert!(matches!(result, Err(ApiError::NotFound)), "{bad:?}");
        }
        assert_eq!(query(None, None).page::<Cursor>(5).unwrap().cursor, None);
    }

    #[tokio::test]
    async fn a_query_string_that_does_not_parse_is_not_found() {
        for (uri, found) in [
            ("/?limit=5", true),
            ("/?limit=5&limit=6", false),
            ("/?cursor=a&cursor=b", false),
        ] {
            let (mut parts, ()) = axum::http::Request::builder()
                .uri(uri)
                .body(())
                .unwrap()
                .into_parts();
            let result = PageQuery::from_request_parts(&mut parts, &()).await;
            assert_eq!(result.is_ok(), found, "{uri}");
            if !found {
                assert!(matches!(result, Err(ApiError::NotFound)), "{uri}");
            }
        }
    }

    #[test]
    fn the_cursor_comes_only_with_a_full_page() {
        let rows = [json!(1), json!(2), json!(3)];
        assert_eq!(next_cursor(&rows, 3, Clone::clone), Some(json!(3)));
        assert_eq!(next_cursor(&rows, 4, Clone::clone), None);
        assert_eq!(next_cursor(&rows[..0], 0, Clone::clone), None);
    }
}
