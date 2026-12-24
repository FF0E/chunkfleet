//! The panel's API, which the pages use: sign in, nodes, modules, instances, settings and
//! notices. Every route but signing in needs the admin password, and writes sent from another
//! site's page are refused.

mod instances;
mod modules;
mod nodes;
mod session;
mod settings;

use crate::app::App;
use crate::auth;
use crate::notices;
use crate::web::bad;
use axum::Json;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use serde_json::{Value, json};
use std::sync::Arc;

/// An error answer: `{"error": "..."}` with a status.
pub struct ApiError(pub StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        bad(self.0, &self.1)
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        let e: anyhow::Error = e.into();
        tracing::warn!("{e:#}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

pub fn refuse(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}

pub type Out = Result<Json<Value>, ApiError>;

pub fn routes(app: Arc<App>) -> axum::Router<Arc<App>> {
    let admin = axum::Router::new()
        .route("/api/nodes", get(nodes::list).post(nodes::add))
        .route("/api/nodes/{id}", patch(nodes::edit).delete(nodes::remove))
        .route("/api/nodes/{id}/install", post(nodes::install_command))
        .route("/api/modules", get(modules::list))
        .route(
            "/api/modules/upload",
            post(modules::upload).layer(DefaultBodyLimit::max(1 << 30)),
        )
        .route("/api/modules/import", post(modules::import))
        .route("/api/modules/{name}", patch(modules::edit).delete(modules::remove))
        .route("/api/modules/{name}/activate", post(modules::activate))
        .route("/api/modules/{name}/switch", post(modules::switch))
        .route("/api/modules/{name}/restart", post(modules::restart))
        .route(
            "/api/modules/{name}/versions/{version}",
            delete(modules::remove_version),
        )
        .route("/api/instances", get(instances::list))
        .route("/api/instances/{id}", get(instances::one))
        .route("/api/instances/{id}/log", get(instances::log))
        .route("/api/instances/{id}/controls/{control}", post(instances::control))
        .route("/api/players", get(instances::players))
        .route("/api/settings", get(settings::read).patch(settings::edit))
        .route("/api/notices", get(list_notices))
        .layer(middleware::from_fn_with_state(app, require_admin));
    axum::Router::new()
        .route(
            "/api/session",
            get(session::current).post(session::sign_in).delete(session::sign_out),
        )
        .merge(admin)
}

async fn require_admin(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    if !auth::same_origin(req.method(), req.headers()) {
        return bad(StatusCode::FORBIDDEN, "the request came from another site's page");
    }
    let ok = match auth::presented(req.headers()) {
        Some(p) => auth::is_admin(&app.pool, &p).await.unwrap_or(false),
        None => false,
    };
    if !ok {
        return bad(StatusCode::UNAUTHORIZED, "sign in with the admin password");
    }
    next.run(req).await
}

async fn list_notices(State(app): State<Arc<App>>) -> Out {
    Ok(Json(json!(notices::list(&app).await?)))
}
