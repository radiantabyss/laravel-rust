//RA's JSON envelope: {success: true, data} with 200, or {success: false, errors: [...]} with
//400 (or a status the caller picks). The front's Request.js reads exactly this shape.

use laravel::http::{IntoResponse, Response, StatusCode};
use laravel::prelude::Json;
use serde::Serialize;
use serde_json::{Value, json};

pub fn success(data: impl Serialize) -> laravel::Result<Response> {
    let data = serde_json::to_value(data)?;
    Ok(Json(json!({ "success": true, "data": data })).into_response())
}

//success with no data, which PHP sends as an empty array
pub fn ok() -> laravel::Result<Response> {
    success(Value::Array(Vec::new()))
}

pub fn error(errors: impl Into<Errors>) -> laravel::Result<Response> {
    error_with_status(errors, StatusCode::BAD_REQUEST)
}

pub fn error_with_status(errors: impl Into<Errors>, status: StatusCode) -> laravel::Result<Response> {
    Ok(errors.into().into_response_with(status))
}

//a failure a handler or a validator returns with `?`; it renders as an RA error response
pub fn fail(errors: impl Into<Errors>) -> laravel::Error {
    laravel::Error::new(StatusCode::BAD_REQUEST, Fail(errors.into()))
}

//the error messages of a failed request, unique and in order, like Response::error()
#[derive(Debug, Clone, Default)]
pub struct Errors(pub Vec<String>);

impl Errors {
    fn unique(self) -> Vec<String> {
        let mut seen = Vec::new();
        for error in self.0 {
            if !seen.contains(&error) {
                seen.push(error);
            }
        }
        seen
    }

    pub fn into_response_with(self, status: StatusCode) -> Response {
        let body = json!({ "success": false, "errors": self.unique() });
        (status, Json(body)).into_response()
    }
}

impl From<&str> for Errors {
    fn from(error: &str) -> Self {
        Self(vec![error.to_owned()])
    }
}

impl From<String> for Errors {
    fn from(error: String) -> Self {
        Self(vec![error])
    }
}

impl From<Vec<String>> for Errors {
    fn from(errors: Vec<String>) -> Self {
        Self(errors)
    }
}

impl From<Vec<&str>> for Errors {
    fn from(errors: Vec<&str>) -> Self {
        Self(errors.into_iter().map(str::to_owned).collect())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{}", .0.0.join(" "))]
pub struct Fail(pub Errors);
