//! Signing in and out. The password goes to the core once and comes back as a cookie the pages cannot read.

use super::Out;
use crate::app::App;
use crate::auth;
use crate::web::bad;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

pub async fn current(State(app): State<Arc<App>>, headers: HeaderMap) -> Out {
    let signed_in = match auth::presented(&headers) {
        Some(p) => auth::is_admin(&app.pool, &p).await?,
        None => false,
    };
    Ok(Json(json!({"signed_in": signed_in, "name": messages::NAME})))
}

#[derive(Deserialize)]
pub struct SignIn {
    password: String,
}

pub async fn sign_in(State(app): State<Arc<App>>, headers: HeaderMap, Json(s): Json<SignIn>) -> Response {
    if !auth::same_origin(&axum::http::Method::POST, &headers) {
        return bad(StatusCode::FORBIDDEN, "the request came from another site's page");
    }
    match auth::is_admin(&app.pool, s.password.trim()).await {
        Ok(true) => (
            StatusCode::NO_CONTENT,
            [(header::SET_COOKIE, auth::session_cookie(s.password.trim(), &headers))],
        )
            .into_response(),
        Ok(false) => bad(StatusCode::UNAUTHORIZED, "that is not the admin password"),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, &format!("{e:#}")),
    }
}

pub async fn sign_out() -> Response {
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, auth::clear_cookie())]).into_response()
}
