//! Personal access tokens (#38): named keys a person makes for scripts, dashboards and apps,
//! sent as `Authorization: Bearer` on the REST API. Only the hash is kept (the hash of
//! sessions), so the value is shown once. A token acts as its person, never as an admin;
//! which routes take it is the API's rule (`api::access_tokens`).

use chrono::{DateTime, Utc};
use domain::ids::UserId;
use domain::user::{Actor, Role};
use uuid::Uuid;

use crate::store::AccessToken;
use crate::{Auth, AuthError, random_bytes, token_hash};

/// Every token starts with this, so a token is told from a session token (and a secret
/// scanner can find one that leaked) without naming the product.
pub const ACCESS_TOKEN_PREFIX: &str = "pat_";

/// Characters of the token shown in the list, after the prefix.
const HINT_LEN: usize = 4;

/// What a token resolves to: the person it acts as and the token.
#[derive(Debug, Clone)]
pub struct TokenActor {
    /// The person, always with the member role.
    pub actor: Actor,
    pub token: AccessToken,
}

impl Auth {
    /// Make a token for `user`; returns it with its value (the only time the value exists).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn create_access_token(
        &self,
        user: UserId,
        name: &str,
        write: bool,
        expires_at: Option<DateTime<Utc>>,
    ) -> Result<(AccessToken, String), AuthError> {
        use base64::Engine;
        let secret = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<32>());
        let value = format!("{ACCESS_TOKEN_PREFIX}{secret}");
        let t = AccessToken {
            id: Uuid::now_v7(),
            user_id: user,
            name: name.to_string(),
            token_hash: token_hash(&value),
            hint: secret.chars().take(HINT_LEN).collect(),
            write,
            created_at: self.now(),
            expires_at,
            last_used_at: None,
        };
        self.store.insert_access_token(&t).await?;
        Ok((t, value))
    }

    /// A person's tokens, oldest first.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn access_tokens(&self, user: UserId) -> Result<Vec<AccessToken>, AuthError> {
        Ok(self.store.access_tokens(user).await?)
    }

    /// Revoke a token of `user`; `false` when that person has no such token.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn revoke_access_token(&self, user: UserId, id: Uuid) -> Result<bool, AuthError> {
        Ok(self.store.delete_access_token(user, id).await?)
    }

    /// The person a token value acts as, recording the use (at most once a minute). `None`
    /// for a value that is not a token, an unknown, revoked or expired token, and the token
    /// of a disabled or deleted account: the caller answers all of them alike.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn access_token_actor(&self, value: &str) -> Result<Option<TokenActor>, AuthError> {
        if !value.starts_with(ACCESS_TOKEN_PREFIX) {
            return Ok(None);
        }
        let Some(token) = self.store.access_token(&token_hash(value)).await? else {
            return Ok(None);
        };
        let now = self.now();
        if token.expires_at.is_some_and(|at| at <= now) {
            return Ok(None);
        }
        if self.store.is_disabled(token.user_id).await? {
            return Ok(None);
        }
        let Some(user) = self.app.user_opt(token.user_id).await? else {
            return Ok(None);
        };
        self.store.touch_access_token(token.id, now).await?;
        Ok(Some(TokenActor {
            actor: Actor {
                user_id: user.id,
                role: Role::Member,
            },
            token,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SignupMode;
    use crate::tests::{env, su};

    #[tokio::test]
    async fn a_token_acts_as_a_member_until_it_expires_or_is_revoked() {
        let (auth, _, _) = env(SignupMode::Open);
        let (admin, _) = auth.sign_up(su("anna")).await.unwrap();
        assert_eq!(admin.role, Role::Admin);
        let user = admin.id;
        let (t, value) = auth
            .create_access_token(user, "Dashboard", false, None)
            .await
            .unwrap();
        assert!(value.starts_with(ACCESS_TOKEN_PREFIX));
        assert_ne!(t.token_hash, value);
        assert!(value[ACCESS_TOKEN_PREFIX.len()..].starts_with(&t.hint));
        let found = auth.access_token_actor(&value).await.unwrap().unwrap();
        assert_eq!(found.actor.user_id, user);
        assert_eq!(found.actor.role, Role::Member, "never as an admin");
        assert!(!found.token.write);
        let listed = auth.access_tokens(user).await.unwrap();
        assert!(listed[0].last_used_at.is_some(), "the use is recorded");
        // not a token, a session token, a wrong one
        assert!(auth.access_token_actor("abc").await.unwrap().is_none());
        assert!(
            auth.access_token_actor(&format!("{value}x"))
                .await
                .unwrap()
                .is_none()
        );
        // expired
        let past = auth.now() - chrono::Duration::minutes(1);
        let (_, old) = auth
            .create_access_token(user, "Old", true, Some(past))
            .await
            .unwrap();
        assert!(auth.access_token_actor(&old).await.unwrap().is_none());
        // revoked, and only by its person
        let other = UserId(Uuid::now_v7());
        assert!(!auth.revoke_access_token(other, t.id).await.unwrap());
        assert!(auth.revoke_access_token(user, t.id).await.unwrap());
        assert!(auth.access_token_actor(&value).await.unwrap().is_none());
        // a disabled account's token stops
        let (_, kept) = auth
            .create_access_token(user, "Kept", false, None)
            .await
            .unwrap();
        auth.store
            .set_disabled(user, None, Some(auth.now()), None)
            .await
            .unwrap();
        assert!(auth.access_token_actor(&kept).await.unwrap().is_none());
    }
}
