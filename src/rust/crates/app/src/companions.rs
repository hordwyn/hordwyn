use domain::companion::{
    Companion, Invite, LinkRequest, RequestState, UserSnapshot, invite_expiry, merge, unmerge,
    validate_companion_name,
};
use domain::ids::{CompanionId, InviteId, LinkRequestId, UserId};
use domain::user::{Actor, Role, User};

use crate::error::OptionExt;
use crate::ports::{AppEvent, Audience, Notification, Subject};
use crate::{App, AppError, AppResult};

impl App {
    /// # Errors
    /// Invalid name.
    pub async fn create_companion(&self, actor: Actor, name: &str) -> AppResult<Companion> {
        self.add_person(actor, name, None).await
    }

    /// The "Add a person" sheet (design.md 6.7): a name and an optional note.
    ///
    /// # Errors
    /// Invalid name.
    pub async fn add_person(
        &self,
        actor: Actor,
        name: &str,
        notes: Option<String>,
    ) -> AppResult<Companion> {
        validate_companion_name(name)?;
        let c = Companion {
            id: CompanionId(self.uuid()),
            owner: actor.user_id,
            name: name.trim().to_string(),
            avatar_asset: None,
            notes: notes
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty()),
            linked_user: None,
            snapshot: None,
            is_self: false,
            merged_into: None,
            merge: None,
            removed_at: None,
            created_at: self.now(),
            receive: None,
        };
        self.repos.companions.insert(&c).await?;
        self.publish_companion(&c).await;
        Ok(c)
    }

    /// A companion owned by the actor (merged ones included).
    ///
    /// # Errors
    /// Unknown or not owned.
    pub async fn companion(&self, actor: Actor, id: CompanionId) -> AppResult<Companion> {
        let c = self.repos.companions.get(id).await?.found("companion")?;
        if c.owner == actor.user_id {
            Ok(c)
        } else {
            // like an unknown id: no oracle for other people's ids (UX4-17)
            Err(AppError::NotFound("companion"))
        }
    }

    /// Active companions of the actor, self first.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn companions(&self, actor: Actor) -> AppResult<Vec<Companion>> {
        let mut cs = self.repos.companions.by_owner(actor.user_id).await?;
        cs.retain(Companion::is_active);
        cs.sort_by(|a, b| b.is_self.cmp(&a.is_self).then(a.name.cmp(&b.name)));
        Ok(cs)
    }

    /// Follow `merged_into` to the companion that now stands for `id`.
    ///
    /// # Errors
    /// Unknown or not owned.
    pub async fn resolve_companion(&self, actor: Actor, id: CompanionId) -> AppResult<Companion> {
        let mut c = self.companion(actor, id).await?;
        // merge chains are short; the bound protects against corrupt cycles
        for _ in 0..32 {
            match c.merged_into {
                Some(next) => c = self.companion(actor, next).await?,
                None => return Ok(c),
            }
        }
        Err(AppError::Conflict("companion merge chain too long".into()))
    }

    /// # Errors
    /// Not owned, merged, or invalid name.
    pub async fn update_companion(
        &self,
        actor: Actor,
        id: CompanionId,
        name: Option<String>,
        notes: Option<Option<String>>,
    ) -> AppResult<Companion> {
        let mut c = self.companion(actor, id).await?;
        c.ensure_active()?;
        if let Some(n) = name {
            validate_companion_name(&n)?;
            c.name = n.trim().to_string();
        }
        if let Some(n) = notes {
            c.notes = n;
        }
        self.repos.companions.update(&c).await?;
        self.publish_companion(&c).await;
        Ok(c)
    }

    /// Delete a companion. One that sessions name (directly or through a merge) is removed
    /// instead: hidden from People and the pickers, its link ended, its name kept for the
    /// history ("delete keeps history", design.md 6.7).
    ///
    /// # Errors
    /// Self-companion, already merged or removed, or not owned.
    pub async fn delete_companion(&self, actor: Actor, id: CompanionId) -> AppResult<()> {
        let mut c = self.companion(actor, id).await?;
        c.ensure_active()?;
        if c.is_self {
            return Err(AppError::Conflict(
                "the self-companion cannot be deleted".into(),
            ));
        }
        // a link ends for both sides (UX3-17)
        if let Some(linked) = c.linked_user {
            self.end_counterpart(actor.user_id, linked).await?;
        }
        let mut referenced = vec![id];
        referenced.extend(
            self.repos
                .companions
                .by_owner(actor.user_id)
                .await?
                .into_iter()
                .filter(|o| o.merged_into == Some(id))
                .map(|o| o.id),
        );
        // a companion others were merged into stays as well: deleting it would let them return
        if referenced.len() > 1
            || !self
                .repos
                .sessions
                .with_participants(&referenced)
                .await?
                .is_empty()
        {
            if let Some(linked) = c.linked_user {
                let user = self.user(linked).await?;
                c.demote(UserSnapshot {
                    display_name: user.display_name,
                    avatar_asset: None,
                });
            }
            c.removed_at = Some(self.now());
            self.repos.companions.update(&c).await?;
            self.publish_companion(&c).await;
            return Ok(());
        }
        self.repos.companions.delete(id).await?;
        self.publish_companion(&c).await;
        Ok(())
    }

    /// Ask `target` to accept that this companion stands for them.
    ///
    /// # Errors
    /// Not owned, self/merged/already linked companion, unknown target, or the owner already
    /// has a companion linked to the target.
    pub async fn request_link(
        &self,
        actor: Actor,
        id: CompanionId,
        target: UserId,
    ) -> AppResult<LinkRequest> {
        let c = self.companion(actor, id).await?;
        c.ensure_active()?;
        if c.is_self || c.linked_user.is_some() {
            return Err(AppError::Conflict("companion is already linked".into()));
        }
        if target == actor.user_id {
            return Err(AppError::Conflict("use the self-companion instead".into()));
        }
        self.user(target).await?;
        let owned = self.repos.companions.by_owner(actor.user_id).await?;
        if owned.iter().any(|o| o.linked_user == Some(target)) {
            return Err(AppError::Conflict(
                "another companion is already linked to this user".into(),
            ));
        }
        let req = LinkRequest {
            id: LinkRequestId(self.uuid()),
            companion_id: id,
            from: actor.user_id,
            to: target,
            state: RequestState::Pending,
            created_at: self.now(),
        };
        self.repos.link_requests.insert(&req).await?;
        self.publish(AppEvent::entity_updated(
            "link_request",
            req.id.0,
            vec![req.from, req.to],
        ))
        .await;
        let from = self.user(actor.user_id).await?;
        self.notify(
            Notification::new(
                "social.link_request",
                Audience::Users(vec![target]),
                format!("link-request:{}", req.id.0),
            )
            .arg("from", from.display_name)
            .arg("companion", c.name.clone())
            .subject(Subject {
                companion: Some(c.id),
                ..Subject::default()
            })
            .link("/people"),
        )
        .await;
        Ok(req)
    }

    /// Pending link requests addressed to the actor.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn link_requests(&self, actor: Actor) -> AppResult<Vec<LinkRequest>> {
        Ok(self.repos.link_requests.pending_for(actor.user_id).await?)
    }

    async fn pending_request_for(&self, actor: Actor, id: LinkRequestId) -> AppResult<LinkRequest> {
        let req = self
            .repos
            .link_requests
            .get(id)
            .await?
            .found("link request")?;
        if req.to != actor.user_id {
            return Err(AppError::Forbidden);
        }
        if req.state != RequestState::Pending {
            return Err(AppError::Conflict("request is no longer pending".into()));
        }
        Ok(req)
    }

    /// Accept a link request without adding the requester to the actor's People (the link
    /// stays one way, as before 1.1.0); see [`App::accept_link_adding`].
    ///
    /// # Errors
    /// As [`App::accept_link_adding`].
    pub async fn accept_link(&self, actor: Actor, id: LinkRequestId) -> AppResult<Companion> {
        self.accept_link_adding(actor, id, false).await
    }

    /// Accept a link request: the requester's entry now stands for the actor. With `add_back`
    /// (the ticked "Add <name> to your people" of the dialog, #15) the requester joins the
    /// actor's People, linked: both have agreed. The sessions the requester logged with the
    /// actor before are offered once (#19, design Q7).
    ///
    /// # Errors
    /// Not addressed to the actor, not pending, or the companion changed meanwhile.
    pub async fn accept_link_adding(
        &self,
        actor: Actor,
        id: LinkRequestId,
        add_back: bool,
    ) -> AppResult<Companion> {
        let mut req = self.pending_request_for(actor, id).await?;
        let mut c = self
            .repos
            .companions
            .get(req.companion_id)
            .await?
            .found("companion")?;
        c.ensure_active()?;
        if c.linked_user.is_some() {
            return Err(AppError::Conflict("companion is already linked".into()));
        }
        c.linked_user = Some(actor.user_id);
        c.snapshot = None;
        self.repos.companions.update(&c).await?;
        req.state = RequestState::Accepted;
        self.repos.link_requests.update(&req).await?;
        self.publish_companion(&c).await;
        let me = self.user(actor.user_id).await?;
        self.notify(
            Notification::new(
                "social.link_accepted",
                Audience::Users(vec![req.from]),
                format!("link-accepted:{}", req.id.0),
            )
            .arg("user", me.display_name)
            .arg("companion", c.name.clone())
            .subject(Subject {
                companion: Some(c.id),
                ..Subject::default()
            })
            .link("/people"),
        )
        .await;
        if add_back {
            self.add_linked_person(actor, req.from).await?;
        }
        self.make_offer(actor.user_id, req.from).await?;
        Ok(c)
    }

    /// Add an account that is linked to the actor (an entry of theirs stands for the actor)
    /// to the actor's People, linked (#15): the way back of a link accepted before 1.1.0, or
    /// of one accepted with the tick removed. An entry linked to them already is answered.
    ///
    /// # Errors
    /// `Forbidden` when no entry of `user` is linked to the actor.
    pub async fn add_linked_person(&self, actor: Actor, user: UserId) -> AppResult<Companion> {
        if let Some(c) = self.linked_entry(actor.user_id, user).await? {
            return Ok(c);
        }
        let linked = self
            .repos
            .companions
            .linked_to(actor.user_id)
            .await?
            .into_iter()
            .any(|c| c.owner == user && c.is_active() && !c.is_self);
        if !linked || user == actor.user_id {
            return Err(AppError::Forbidden);
        }
        let other = self.user(user).await?;
        let c = Companion {
            id: CompanionId(self.uuid()),
            owner: actor.user_id,
            name: other.display_name,
            avatar_asset: None,
            notes: None,
            linked_user: Some(user),
            snapshot: None,
            is_self: false,
            merged_into: None,
            merge: None,
            removed_at: None,
            created_at: self.now(),
            receive: None,
        };
        self.repos.companions.insert(&c).await?;
        self.publish_companion(&c).await;
        Ok(c)
    }

    /// Accounts linked to the actor that are not in the actor's People ("Linked with you,
    /// not in your people", #15), with their display names, by name.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn one_way_links(&self, actor: Actor) -> AppResult<Vec<(UserId, String)>> {
        let mut out: Vec<(UserId, String)> = Vec::new();
        for c in self.repos.companions.linked_to(actor.user_id).await? {
            if c.owner == actor.user_id
                || c.is_self
                || !c.is_active()
                || out.iter().any(|(u, _)| *u == c.owner)
                || self.linked_entry(actor.user_id, c.owner).await?.is_some()
            {
                continue;
            }
            if let Some(u) = self.user_opt(c.owner).await? {
                out.push((u.id, u.display_name));
            }
        }
        out.sort_by(|a, b| a.1.cmp(&b.1));
        Ok(out)
    }

    /// # Errors
    /// Not addressed to the actor or not pending.
    pub async fn decline_link(&self, actor: Actor, id: LinkRequestId) -> AppResult<()> {
        let mut req = self.pending_request_for(actor, id).await?;
        req.state = RequestState::Declined;
        self.repos.link_requests.update(&req).await?;
        Ok(())
    }

    /// End a link (demotion). Allowed for the owner and for the linked user. The companion
    /// keeps a snapshot of the user's name; history is untouched. The other side's companion
    /// for the owner, if any, is unlinked too (UX3-17).
    ///
    /// # Errors
    /// Neither owner nor linked user, or the self-companion.
    pub async fn unlink_companion(&self, actor: Actor, id: CompanionId) -> AppResult<Companion> {
        let mut c = self.repos.companions.get(id).await?.found("companion")?;
        let Some(linked) = c.linked_user else {
            return Ok(c);
        };
        if c.owner != actor.user_id && linked != actor.user_id {
            return Err(AppError::Forbidden);
        }
        if c.is_self {
            return Err(AppError::Conflict("the self-companion stays linked".into()));
        }
        self.end_counterpart(c.owner, linked).await?;
        let user = self.user(linked).await?;
        c.demote(UserSnapshot {
            display_name: user.display_name,
            avatar_asset: None,
        });
        self.repos.companions.update(&c).await?;
        self.publish_companion(&c).await;
        Ok(c)
    }

    /// The companions of `other` that stand for `user` lose their link too (UX3-17): a link
    /// ends for both sides, whoever ends it, so neither keeps seeing the other's shared
    /// sessions or link-only lists. Each keeps a snapshot of the name.
    async fn end_counterpart(&self, user: UserId, other: UserId) -> AppResult<()> {
        if user == other {
            return Ok(());
        }
        let name = self.user(user).await?.display_name;
        for mut o in self.repos.companions.by_owner(other).await? {
            if o.is_self || o.linked_user != Some(user) {
                continue;
            }
            o.demote(UserSnapshot {
                display_name: name.clone(),
                avatar_asset: None,
            });
            self.repos.companions.update(&o).await?;
            self.publish_companion(&o).await;
        }
        Ok(())
    }

    /// Merge the duplicate `remove` into `keep`.
    ///
    /// # Errors
    /// Not owned or a merge rule is violated (see [`domain::companion::merge`]).
    pub async fn merge_companions(
        &self,
        actor: Actor,
        keep: CompanionId,
        remove: CompanionId,
    ) -> AppResult<Companion> {
        let mut k = self.companion(actor, keep).await?;
        let mut r = self.companion(actor, remove).await?;
        merge(&mut k, &mut r, self.now())?;
        self.repos
            .companions
            .update_many(&[k.clone(), r.clone()])
            .await?;
        self.publish_companion(&k).await;
        self.publish_companion(&r).await;
        Ok(k)
    }

    /// Undo a merge from its record (DEC-017): `remove` is active again and gets back what
    /// moved to the companion it was merged into.
    ///
    /// # Errors
    /// Not owned, not merged, or the kept companion is gone or no longer active.
    pub async fn unmerge_companion(
        &self,
        actor: Actor,
        remove: CompanionId,
    ) -> AppResult<Companion> {
        let mut r = self.companion(actor, remove).await?;
        let Some(keep) = r.merged_into else {
            return Err(AppError::Conflict("companion is not merged".into()));
        };
        let mut k = self.companion(actor, keep).await?;
        // the kept one merged on (a chain) or removed: a state conflict like "not merged"
        // (409, as the route promises), not invalid input (UX3-21)
        k.ensure_active()
            .map_err(|e| AppError::Conflict(e.to_string()))?;
        unmerge(&mut k, &mut r)?;
        self.repos
            .companions
            .update_many(&[k.clone(), r.clone()])
            .await?;
        self.publish_companion(&k).await;
        self.publish_companion(&r).await;
        Ok(r)
    }

    /// The companions merged straight into `keep` (each can be unmerged).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn merged_into(&self, actor: Actor, keep: CompanionId) -> AppResult<Vec<Companion>> {
        let mut out: Vec<Companion> = self
            .repos
            .companions
            .by_owner(actor.user_id)
            .await?
            .into_iter()
            .filter(|c| c.merged_into == Some(keep))
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Pending link requests the actor sent ("Link request sent" on the card).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn sent_link_requests(&self, actor: Actor) -> AppResult<Vec<LinkRequest>> {
        Ok(self.repos.link_requests.pending_from(actor.user_id).await?)
    }

    /// Promote a companion to a user: create a single-use invite. Returns the invite and the
    /// plain token (only its hash is stored).
    ///
    /// # Errors
    /// Not the owner (or admin), or a self/merged/linked companion.
    pub async fn promote_companion(
        &self,
        actor: Actor,
        id: CompanionId,
        email: Option<String>,
    ) -> AppResult<(Invite, String)> {
        let c = self.repos.companions.get(id).await?.found("companion")?;
        if c.owner != actor.user_id && !actor.is_admin() {
            return Err(AppError::Forbidden);
        }
        c.ensure_active()?;
        if c.is_self || c.linked_user.is_some() {
            return Err(AppError::Conflict("companion is already linked".into()));
        }
        let token = self.ids.new_token();
        let now = self.now();
        let invite = Invite {
            id: InviteId(self.uuid()),
            companion_id: id,
            invited_by: actor.user_id,
            email,
            token_hash: self.ids.hash_token(&token),
            state: RequestState::Pending,
            expires_at: invite_expiry(now),
            created_at: now,
        };
        self.repos.invites.insert(&invite).await?;
        Ok((invite, token))
    }

    /// Accept an invite: create the account and link the companion. The new user immediately
    /// sees shared sessions they took part in.
    ///
    /// # Errors
    /// Unknown, used or expired token; invalid or taken username.
    pub async fn accept_invite(
        &self,
        token: &str,
        username: &str,
        display_name: &str,
    ) -> AppResult<User> {
        let mut invite = self
            .repos
            .invites
            .by_token_hash(&self.ids.hash_token(token))
            .await?
            .found("invite")?;
        if invite.state != RequestState::Pending || invite.expires_at <= self.now() {
            return Err(AppError::Conflict("invite is no longer valid".into()));
        }
        let mut c = self
            .repos
            .companions
            .get(invite.companion_id)
            .await?
            .found("companion")?;
        c.ensure_active()?;
        if c.linked_user.is_some() {
            return Err(AppError::Conflict("companion is already linked".into()));
        }
        let user = self
            .register_user(username, display_name, invite.email.clone(), Role::Member)
            .await?;
        c.linked_user = Some(user.id);
        self.repos.companions.update(&c).await?;
        invite.state = RequestState::Accepted;
        self.repos.invites.update(&invite).await?;
        self.publish_companion(&c).await;
        // the sessions the inviter logged with the entry are offered once (#19, Q7)
        self.make_offer(user.id, c.owner).await?;
        Ok(user)
    }

    /// Would [`App::accept_invite`] accept this token now (pending, not expired, companion
    /// active and not linked)? Lets sign-up refuse a bad invite before anything else.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn invite_is_valid(&self, token: &str) -> AppResult<bool> {
        let Some(invite) = self
            .repos
            .invites
            .by_token_hash(&self.ids.hash_token(token))
            .await?
        else {
            return Ok(false);
        };
        if invite.state != RequestState::Pending || invite.expires_at <= self.now() {
            return Ok(false);
        }
        let c = self.repos.companions.get(invite.companion_id).await?;
        Ok(c.is_some_and(|c| c.is_active() && c.linked_user.is_none()))
    }

    async fn publish_companion(&self, c: &Companion) {
        let mut audience = vec![c.owner];
        audience.extend(c.linked_user.filter(|u| *u != c.owner));
        self.publish(AppEvent::entity_updated("companion", c.id.0, audience))
            .await;
    }
}
