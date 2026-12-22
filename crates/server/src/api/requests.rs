//! `GET /api/requests`, `/api/requests/more` and `/api/requests/records/{id}`: the request portal.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use ts_rs::TS;

use super::extract::{Access, ProductOwner};
use crate::auth::access::{Assignment, assignments, may_open_request, may_work_in};
use crate::auth::cookies;
use crate::error::{ApiError, Result};
use crate::state::AppState;
use crate::views::error::store_error;
use crate::views::paging::PageQuery;
use crate::views::request_access::request_scope;
use crate::views::request_list::{RequestCounts, RequestCursor, request_counts, request_page};
use crate::views::request_status::{
    RequestFilter, RequestListRow, Viewer, list_requests, logins_of,
};
use crate::views::request_story::{RequestStory, request_story};
use crate::views::rows::{History, RowFilter};

pub const REQUEST_PRODUCT_COOKIE: &str = "bauherr-request-product";
/// How many requests a first or next page holds.
pub const REQUEST_PAGE: i64 = 50;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/requests", get(requests))
        .route("/requests/more", get(more))
        .route("/requests/records/{record_id}", get(story))
}

/// A Product the person may read requests of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ListedProduct {
    pub id: i64,
    pub name: String,
    pub workspace: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestsView {
    pub products: Vec<ListedProduct>,
    pub product: Option<ListedProduct>,
    pub show: RequestFilter,
    pub counts: Option<RequestCounts>,
    pub list: Vec<RequestListRow>,
    pub cursor: Option<RequestCursor>,
    pub staff: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestsMore {
    pub list: Vec<RequestListRow>,
    pub cursor: Option<RequestCursor>,
}

#[derive(Debug, Default, Deserialize)]
struct PortalQuery {
    product: Option<String>,
    show: Option<String>,
}

const FILTERS: [RequestFilter; 4] = [
    RequestFilter::Open,
    RequestFilter::Live,
    RequestFilter::Closed,
    RequestFilter::Mine,
];

fn filter_of(word: Option<&str>) -> RequestFilter {
    FILTERS
        .into_iter()
        .find(|filter| Some(filter_word(*filter)) == word)
        .unwrap_or(RequestFilter::Open)
}

async fn products_in(
    pool: &PgPool,
    workspace: i64,
    only: Option<&[i64]>,
) -> sqlx::Result<Vec<ListedProduct>> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, name FROM products WHERE workspace_id = $1 AND ($2::bigint[] IS NULL OR id = ANY($2)) \
         ORDER BY name, id",
    )
    .bind(workspace)
    .bind(only)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| ListedProduct {
            id,
            name,
            workspace,
        })
        .collect())
}

/// The Products the person may read requests of: those of their assignments (a Product owner), or all of
/// the current Workspace (a Bauherr who works in it).
async fn readable_products(pool: &PgPool, access: &Access) -> sqlx::Result<Vec<ListedProduct>> {
    if access.account.role.is_bauherr() {
        let Some(current) = &access.current else {
            return Ok(Vec::new());
        };
        if !may_work_in(pool, &access.account, current.id).await? {
            return Ok(Vec::new());
        }
        return products_in(pool, current.id, None).await;
    }
    let mut found = Vec::new();
    for row in assignments(pool, access.account.id).await? {
        let only = match &row.reach {
            Assignment::Workspace => None,
            Assignment::Products(ids) => Some(ids.as_slice()),
        };
        found.extend(products_in(pool, row.workspace_id, only).await?);
    }
    Ok(found)
}

async fn viewer_of(pool: &PgPool, access: &Access) -> sqlx::Result<Viewer> {
    let sent = sqlx::query_scalar(
        "SELECT record_id FROM request_drafts WHERE created_by = $1 AND record_id IS NOT NULL",
    )
    .bind(&access.account.email)
    .fetch_all(pool)
    .await?;
    Ok(Viewer {
        forge_logins: logins_of(access.account.github_login.as_deref()),
        sent_record_ids: sent,
    })
}

fn row_filter(product: &ListedProduct, state: &AppState) -> RowFilter {
    let mut filter = RowFilter::new(product.workspace, state.clock.now()).product(product.id);
    filter.history = History::All;
    filter
}

async fn requests(
    State(state): State<AppState>,
    ProductOwner(access): ProductOwner,
    headers: HeaderMap,
    query: Result<Query<PortalQuery>, QueryRejection>,
) -> Result<Json<RequestsView>> {
    let query = query.map(|Query(query)| query).unwrap_or_default();
    let show = filter_of(query.show.as_deref());
    let products = readable_products(&state.pool, &access).await?;
    let remembered = cookies::read(&headers, REQUEST_PRODUCT_COOKIE);
    let named = |word: Option<&str>| {
        products
            .iter()
            .find(|product| word.is_some_and(|word| word == product.id.to_string()))
    };
    let chosen = named(query.product.as_deref())
        .or_else(|| named(remembered))
        .or_else(|| products.first())
        .cloned();
    let staff = access.account.role.is_bauherr();
    let Some(product) = chosen else {
        return Ok(Json(RequestsView {
            products,
            product: None,
            show,
            counts: None,
            list: Vec::new(),
            cursor: None,
            staff,
        }));
    };
    let viewer = viewer_of(&state.pool, &access).await?;
    let filter = row_filter(&product, &state);
    let counts = request_counts(&state.pool, &filter, &viewer).await?;
    let page = request_page(&state.pool, &filter, &viewer, show, None, REQUEST_PAGE).await?;
    Ok(Json(RequestsView {
        products,
        product: Some(product),
        show,
        counts: Some(counts),
        list: list_requests(&page.rows, &viewer),
        cursor: page.cursor,
        staff,
    }))
}

#[derive(Debug, Deserialize)]
struct MoreQuery {
    product: Option<String>,
    show: Option<String>,
}

async fn more(
    State(state): State<AppState>,
    ProductOwner(access): ProductOwner,
    page: PageQuery,
    query: Result<Query<MoreQuery>, QueryRejection>,
) -> Result<Json<RequestsMore>> {
    let Query(query) = query.map_err(|_| ApiError::NotFound)?;
    let product_id = positive(query.product.as_deref()).ok_or(ApiError::NotFound)?;
    let show = FILTERS
        .into_iter()
        .find(|filter| Some(filter_word(*filter)) == query.show.as_deref())
        .ok_or(ApiError::NotFound)?;
    let page = page.page::<RequestCursor>(REQUEST_PAGE)?;
    let cursor = page.cursor.ok_or(ApiError::NotFound)?;
    let after = (cursor.instant().ok_or(ApiError::NotFound)?, cursor.id);
    let product = readable_products(&state.pool, &access)
        .await?
        .into_iter()
        .find(|product| product.id == product_id)
        .ok_or(ApiError::NotFound)?;
    let viewer = viewer_of(&state.pool, &access).await?;
    let rows = request_page(
        &state.pool,
        &row_filter(&product, &state),
        &viewer,
        show,
        Some(after),
        page.limit,
    )
    .await?;
    Ok(Json(RequestsMore {
        list: list_requests(&rows.rows, &viewer),
        cursor: rows.cursor,
    }))
}

async fn story(
    State(state): State<AppState>,
    ProductOwner(access): ProductOwner,
    Path(record_id): Path<String>,
) -> Result<Json<RequestStory>> {
    let record_id = positive(Some(&record_id)).ok_or(ApiError::NotFound)?;
    let scope = request_scope(&state.pool, record_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !may_open_request(
        &state.pool,
        &access.account,
        scope.workspace,
        Some(scope.product),
    )
    .await?
    {
        return Err(ApiError::NotFound);
    }
    let mut conn = state.pool.acquire().await?;
    request_story(&mut conn, scope.workspace, record_id, state.clock.now())
        .await
        .map_err(store_error)?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

fn positive(text: Option<&str>) -> Option<i64> {
    text?.parse::<i64>().ok().filter(|id| *id > 0)
}

fn filter_word(filter: RequestFilter) -> &'static str {
    match filter {
        RequestFilter::Open => "open",
        RequestFilter::Live => "live",
        RequestFilter::Closed => "closed",
        RequestFilter::Mine => "mine",
    }
}
