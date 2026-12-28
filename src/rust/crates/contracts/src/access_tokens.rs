//! Personal access tokens (#38) in Settings > Integrations: `GET /access-tokens` and the
//! answers of its REST routes. A token is sent as `Authorization: Bearer <value>`.

use serde::{Deserialize, Serialize};
#[cfg(feature = "openapi")]
use utoipa::ToSchema;

/// Longest token name, in characters.
pub const TOKEN_NAME_MAX_CHARS: usize = 60;
/// Most tokens one person may have.
pub const TOKENS_PER_PERSON: usize = 25;
/// Longest lifetime of a token that expires, in days.
pub const TOKEN_MAX_DAYS: u32 = 3650;

/// A token (its value is shown once, at creation).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct AccessTokenDto {
    pub id: String,
    pub name: String,
    /// The first characters after the prefix, to tell tokens apart.
    pub hint: String,
    /// `false`: read only (GET and HEAD).
    pub write: bool,
    pub created_at: String,
    pub expires_at: Option<String>,
    /// At most once a minute.
    pub last_used_at: Option<String>,
}

/// A new token.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct NewAccessTokenDto {
    pub name: String,
    /// `true`: read and write; `false`: read only.
    pub write: bool,
    /// Days until it expires (1 to [`TOKEN_MAX_DAYS`]); none: it does not expire.
    pub expires_in_days: Option<u32>,
}

/// The answer of `POST /access-tokens`: the only time the value is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct AccessTokenCreatedDto {
    pub token: AccessTokenDto,
    pub value: String,
}
