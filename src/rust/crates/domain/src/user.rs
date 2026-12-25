//! User accounts and roles.

use serde::{Deserialize, Serialize};

use crate::DomainError;
use crate::Timestamp;
use crate::ids::{CompanionId, UserId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Admin,
    Member,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub username: String,
    pub display_name: String,
    pub email: Option<String>,
    pub role: Role,
    /// The companion that represents this user in their own address book.
    pub self_companion: CompanionId,
    /// Privacy (D-9): sessions this user logged are visible to linked participants.
    #[serde(default = "default_true")]
    pub share_sessions: bool,
    /// Language for pages, notifications and emails (`en`, `de`); `None` follows the browser
    /// and then the brand default (DEC-201).
    #[serde(default)]
    pub locale: Option<String>,
    /// IANA time zone (`Europe/Berlin`) for days, "today" and times (DEC-239); `None` follows
    /// the brand default, then UTC.
    #[serde(default)]
    pub time_zone: Option<String>,
    /// The language titles and names are shown in (ISO 639-1, issue #10, DEC-887): any language
    /// the sources offer ([`crate::language::CONTENT_LANGUAGES`]); `None` follows `locale`
    /// and was never chosen, [`crate::language::SAME_AS_APP`] follows `locale` by choice.
    #[serde(default)]
    pub content_language: Option<String>,
    /// How sessions of linked accounts arrive unless chosen per person (issue #19, design
    /// Q4): "Add automatically" by default.
    #[serde(default)]
    pub receive_default: crate::companion::Receive,
    pub created_at: Timestamp,
}

const fn default_true() -> bool {
    true
}

impl User {
    /// The language chosen for titles and names; `None` follows the app language (never
    /// chosen, or "Same as the app language").
    #[must_use]
    pub fn chosen_content_language(&self) -> Option<&str> {
        self.content_language
            .as_deref()
            .filter(|l| *l != crate::language::SAME_AS_APP)
    }

    /// The language this person reads titles and names in: their choice, else their app
    /// language, else `instance` (the instance language); `None` when none of them is offered.
    #[must_use]
    pub fn title_language(&self, instance: Option<&str>) -> Option<&'static str> {
        self.chosen_content_language()
            .or(self.locale.as_deref())
            .or(instance)
            .and_then(crate::language::content_language)
    }
}

/// The authenticated caller of a use-case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actor {
    pub user_id: UserId,
    pub role: Role,
}

impl Actor {
    #[must_use]
    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin
    }
}

/// # Errors
/// Usernames are 3..=32 characters of `[a-z0-9_.-]`.
pub fn validate_username(name: &str) -> Result<(), DomainError> {
    let ok = (3..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-".contains(c));
    if ok {
        Ok(())
    } else {
        Err(DomainError::invalid(
            "username",
            "use 3 to 32 characters: a-z, 0-9, _ . -",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(content: Option<&str>, locale: Option<&str>) -> User {
        User {
            id: UserId(uuid::Uuid::nil()),
            username: "robin".into(),
            display_name: "Robin".into(),
            email: None,
            role: Role::Member,
            self_companion: CompanionId(uuid::Uuid::nil()),
            share_sessions: true,
            locale: locale.map(Into::into),
            time_zone: None,
            content_language: content.map(Into::into),
            receive_default: crate::companion::Receive::Auto,
            created_at: chrono::DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn titles_follow_the_choice_then_the_app_language_then_the_instance() {
        assert_eq!(
            user(Some("ru"), Some("de")).title_language(Some("en")),
            Some("ru")
        );
        assert_eq!(
            user(None, Some("de")).title_language(Some("en")),
            Some("de")
        );
        assert_eq!(user(None, None).title_language(Some("en")), Some("en"));
        assert_eq!(user(None, None).title_language(None), None);
    }
}
