use bauherr_core::lifecycle::deploy::{STAGING_DEPLOYMENT, STAGING_VERSION, names_of};
use bauherr_core::lifecycle::{CAPS, Config};
use bauherr_core::limits::js_trim;
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor};

#[derive(FromRow)]
struct ProductRow {
    staging_url: Option<String>,
    deploy_checks: Option<String>,
    deploy_wait_minutes: i32,
    risk_areas: Json<Vec<String>>,
    required_checks: Option<String>,
    auto_close: bool,
}

const NO_PRODUCT: ProductRow = ProductRow {
    staging_url: None,
    deploy_checks: None,
    deploy_wait_minutes: 60,
    risk_areas: Json(Vec::new()),
    required_checks: None,
    auto_close: true,
};

/// The settings of the record's Product as the lifecycle reads them; the defaults when there is no such record.
pub async fn lifecycle_config(db: impl PgExecutor<'_>, record_id: i64) -> sqlx::Result<Config> {
    let row: Option<ProductRow> = sqlx::query_as(
        "SELECT p.staging_url, p.deploy_checks, p.deploy_wait_minutes, p.risk_areas, p.required_checks,
           p.auto_close
         FROM records r JOIN products p ON p.id = r.product_id WHERE r.id = $1",
    )
    .bind(record_id)
    .fetch_optional(db)
    .await?;
    let row = row.unwrap_or(NO_PRODUCT);
    let mut deploy_names = names_of(row.deploy_checks.as_deref());
    if !js_trim(row.staging_url.as_deref().unwrap_or_default()).is_empty() {
        deploy_names.extend([STAGING_DEPLOYMENT, STAGING_VERSION].map(str::to_owned));
    }
    let required_check_names = names_of(row.required_checks.as_deref());
    Ok(Config {
        caps: CAPS,
        risk_areas: row.risk_areas.0,
        deploy_checks: !deploy_names.is_empty(),
        deploy_names,
        deploy_wait_minutes: i64::from(row.deploy_wait_minutes),
        required_checks: !required_check_names.is_empty(),
        required_check_names,
        auto_close: row.auto_close,
    })
}
