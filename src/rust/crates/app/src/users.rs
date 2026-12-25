use domain::companion::{Companion, UserSnapshot};
use domain::ids::{CompanionId, UserId};
use domain::user::{Actor, Role, User, validate_username};

use crate::error::OptionExt;
use crate::ports::{AppEvent, Audience, Notification, RepoError};
use crate::{App, AppError, AppResult};

impl App {
    /// Create a user and their self-companion. Credentials are handled by `auth`.
    ///
    /// # Errors
    /// Invalid or taken username.
    pub async fn register_user(
        &self,
        username: &str,
        display_name: &str,
        email: Option<String>,
        role: Role,
    ) -> AppResult<User> {
        validate_username(username)?;
        domain::companion::validate_companion_name(display_name)?;
        if self.repos.users.by_username(username).await?.is_some() {
            return Err(AppError::Conflict("username is taken".into()));
        }
        let now = self.now();
        let user_id = UserId(self.uuid());
        let self_companion = Companion {
            id: CompanionId(self.uuid()),
            owner: user_id,
            name: display_name.to_string(),
            avatar_asset: None,
            notes: None,
            linked_user: Some(user_id),
            snapshot: None,
            is_self: true,
            merged_into: None,
            merge: None,
            removed_at: None,
            created_at: now,
            receive: None,
        };
        let user = User {
            id: user_id,
            username: username.to_string(),
            display_name: display_name.to_string(),
            email,
            role,
            self_companion: self_companion.id,
            share_sessions: true,
            locale: None,
            content_language: None,
            time_zone: None,
            receive_default: domain::companion::Receive::Auto,
            created_at: now,
        };
        self.repos
            .users
            .insert_with_self(&user, &self_companion)
            .await
            .map_err(|e| match e {
                RepoError::Duplicate(m) => AppError::Conflict(m),
                e @ RepoError::Backend(_) => AppError::Repo(e),
            })?;
        self.notify(
            Notification::new(
                "admin.signup",
                Audience::Admins,
                format!("user:{}", user.id.0),
            )
            .arg("username", user.username.clone())
            .arg("name", user.display_name.clone()),
        )
        .await;
        Ok(user)
    }

    /// # Errors
    /// Unknown user.
    pub async fn user(&self, id: UserId) -> AppResult<User> {
        self.repos.users.get(id).await?.found("user")
    }

    /// Per-user privacy: whether linked participants see the sessions this user logs.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn set_privacy(&self, actor: Actor, share_sessions: bool) -> AppResult<User> {
        let mut user = self.user(actor.user_id).await?;
        let was = user.share_sessions;
        user.share_sessions = share_sessions;
        self.repos.users.update(&user).await?;
        // what was logged while sharing was off is offered, never copied by itself (#19)
        if share_sessions && !was {
            self.offer_after_sharing_on(actor.user_id).await?;
        }
        Ok(user)
    }

    /// The browser's language for a member without a language for titles (sharing design
    /// Q9): at sign-up, an accepted invite, a sign-in through the identity provider and the
    /// next sign-in, the first language of `accept` (the `Accept-Language` header) that the
    /// title languages offer becomes theirs. A language already chosen stays, and so does
    /// "Same as the app language" (a choice, DEC-917); the app language stays automatic.
    /// Answers the language set, if one was.
    ///
    /// # Errors
    /// Unknown user, storage errors.
    pub async fn adopt_title_language(
        &self,
        user: UserId,
        accept: Option<&str>,
    ) -> AppResult<Option<&'static str>> {
        let mut u = self.user(user).await?;
        if u.content_language.is_some() {
            return Ok(None);
        }
        let Some(lang) = accept.and_then(domain::language::from_accept_language) else {
            return Ok(None);
        };
        u.content_language = Some(lang.to_string());
        self.repos.users.update(&u).await?;
        Ok(Some(lang))
    }

    /// The language the actor reads titles and names in (issue #10, DEC-887): any language of
    /// [`domain::language::CONTENT_LANGUAGES`], stored as its ISO 639-1 code; `None` follows
    /// their app language. The episode job asks the sources in it from its next run.
    ///
    /// # Errors
    /// `Invalid` for a language not offered; storage errors.
    pub async fn set_content_language(
        &self,
        actor: Actor,
        language: Option<&str>,
    ) -> AppResult<User> {
        let language = match language.map(str::trim).filter(|l| !l.is_empty()) {
            None => None,
            Some(l) => Some(
                domain::language::content_language(l)
                    .ok_or_else(|| {
                        domain::DomainError::invalid(
                            "content_language",
                            format!("`{l}` is not a language the sources offer"),
                        )
                    })?
                    .to_string(),
            ),
        };
        let mut user = self.user(actor.user_id).await?;
        // "Same as the app language" is stored as a choice too (R3-05, DEC-917)
        user.content_language =
            Some(language.unwrap_or_else(|| domain::language::SAME_AS_APP.to_string()));
        self.repos.users.update(&user).await?;
        Ok(user)
    }

    /// Per-user language (`None`: automatic). The caller checks that the locale is supported.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn set_locale(&self, actor: Actor, locale: Option<String>) -> AppResult<User> {
        let mut user = self.user(actor.user_id).await?;
        user.locale = locale;
        self.repos.users.update(&user).await?;
        Ok(user)
    }

    /// Delete an account (admin or the user themself). Companions of other users that were
    /// linked to it are demoted: they keep a snapshot and all history (D-9).
    ///
    /// # Errors
    /// Forbidden or unknown user.
    pub async fn delete_user(&self, actor: Actor, id: UserId) -> AppResult<()> {
        if actor.user_id != id && !actor.is_admin() {
            return Err(AppError::Forbidden);
        }
        let user = self.user(id).await?;
        let snapshot = UserSnapshot {
            display_name: user.display_name.clone(),
            avatar_asset: None,
        };
        let mut demoted = Vec::new();
        for mut c in self.repos.companions.linked_to(id).await? {
            if c.owner == id {
                continue;
            }
            c.demote(snapshot.clone());
            demoted.push(c);
        }
        self.repos.companions.update_many(&demoted).await?;
        self.repos.users.delete(id).await?;
        for c in &demoted {
            self.publish(AppEvent::entity_updated("companion", c.id.0, vec![c.owner]))
                .await;
        }
        Ok(())
    }
}

impl App {
    /// # Errors
    /// Storage errors.
    pub async fn user_count(&self) -> AppResult<u64> {
        Ok(self.repos.users.count().await?)
    }

    /// # Errors
    /// Storage errors.
    pub async fn user_by_username(&self, username: &str) -> AppResult<Option<User>> {
        Ok(self.repos.users.by_username(username).await?)
    }

    /// # Errors
    /// Storage errors.
    pub async fn user_opt(&self, id: UserId) -> AppResult<Option<User>> {
        Ok(self.repos.users.get(id).await?)
    }
}

impl App {
    /// Every account (admin users page). The caller checks the admin role.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn list_users(&self) -> AppResult<Vec<User>> {
        Ok(self.repos.users.list().await?)
    }

    /// Set a user's role without checks; lock-out rules are enforced by the admin API
    /// (`api::admin`), which is the only caller.
    ///
    /// # Errors
    /// Unknown user or storage errors.
    pub async fn set_role_unchecked(&self, id: UserId, role: Role) -> AppResult<User> {
        let mut user = self.user(id).await?;
        user.role = role;
        self.repos.users.update(&user).await?;
        Ok(user)
    }
}
