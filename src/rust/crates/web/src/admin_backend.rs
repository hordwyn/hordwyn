//! The server side of the UX phase 2 server functions (`crate::admin_api`): data-source
//! status and credentials, re-authentication, the setup wizard and the admin area. The
//! server binary implements it on top of `api::admin`, like [`crate::backend::Backend`].

use std::collections::BTreeMap;

use async_trait::async_trait;
use contracts::admin::{
    AdminInviteCreatedDto, AdminInviteDto, AdminOverviewDto, AdminSourceDto, AdminUserDto,
    AskAdminDto, AuditPageDto, AuditQueryDto, BrandCardDto, EvictionDto, InstanceSettingsDto,
    LinkedIdentityDto, MailSettingsDto, MaintenanceDto, MaintenanceInputDto, NewAdminInviteDto,
    NotificationDefaultsDto, OidcAdminDto, ReauthInputDto, ReauthStatusDto, RecoveryCodesDto,
    RewrapDto, SecurityDto, SetupStateDto, SourceStatusPageDto, SourceTestDto, StorageJobsDto,
    TotpEnrolmentDto, UserCredentialDto,
};
use contracts::{SessionDto, SignUpDto};

use crate::backend::BResult;

/// Credential fields by name (`api_key`, `pin`, ...).
pub type Fields = BTreeMap<String, String>;

#[async_trait]
pub trait AdminBackend: Send + Sync {
    // data sources (every signed-in user)
    async fn source_status(&self, token: &str) -> BResult<SourceStatusPageDto>;
    async fn ask_admin(&self, token: &str, b: AskAdminDto) -> BResult<()>;
    async fn my_credentials(&self, token: &str) -> BResult<Vec<UserCredentialDto>>;
    async fn set_my_credential(
        &self,
        token: &str,
        source: &str,
        fields: Fields,
    ) -> BResult<Vec<UserCredentialDto>>;
    async fn clear_my_credential(
        &self,
        token: &str,
        source: &str,
    ) -> BResult<Vec<UserCredentialDto>>;

    // re-authentication (DEC-191)
    async fn reauth_status(&self, token: &str) -> BResult<ReauthStatusDto>;
    /// Returns the status and the regenerated session token.
    async fn reauth(&self, token: &str, b: ReauthInputDto) -> BResult<(ReauthStatusDto, String)>;

    // account security (Settings > Account)
    /// Returns the caller's new session token (every other session is signed out).
    async fn change_password(&self, token: &str, current: &str, new: &str) -> BResult<String>;
    async fn totp_begin(&self, token: &str) -> BResult<TotpEnrolmentDto>;
    async fn totp_confirm(&self, token: &str, code: &str) -> BResult<RecoveryCodesDto>;

    // setup wizard (no session before the first account)
    async fn setup_state(&self, token: Option<&str>) -> BResult<SetupStateDto>;
    async fn setup_account(&self, b: SignUpDto) -> BResult<SessionDto>;
    async fn setup_hosting(&self, token: &str, hosting: &str) -> BResult<SetupStateDto>;
    async fn setup_sources(&self, token: &str) -> BResult<SetupStateDto>;
    async fn setup_complete(&self, token: &str) -> BResult<()>;

    // admin area (admins only)
    async fn overview(&self, token: &str) -> BResult<AdminOverviewDto>;
    async fn settings(&self, token: &str) -> BResult<InstanceSettingsDto>;
    async fn update_settings(
        &self,
        token: &str,
        values: BTreeMap<String, serde_json::Value>,
    ) -> BResult<InstanceSettingsDto>;
    async fn users(&self, token: &str) -> BResult<Vec<AdminUserDto>>;
    async fn set_role(&self, token: &str, id: &str, role: &str) -> BResult<AdminUserDto>;
    async fn set_disabled(&self, token: &str, id: &str, disabled: bool) -> BResult<AdminUserDto>;
    async fn delete_user(&self, token: &str, id: &str) -> BResult<()>;
    /// Users row menu (DEC-336): remove the authenticator; unlink one provider.
    async fn reset_user_totp(&self, token: &str, id: &str) -> BResult<AdminUserDto>;
    async fn unlink_user_identity(&self, token: &str, id: &str, identity: &str) -> BResult<()>;
    async fn invites(&self, token: &str) -> BResult<Vec<AdminInviteDto>>;
    async fn create_invite(
        &self,
        token: &str,
        b: NewAdminInviteDto,
    ) -> BResult<AdminInviteCreatedDto>;
    async fn revoke_invite(&self, token: &str, id: &str) -> BResult<AdminInviteDto>;
    async fn sources(&self, token: &str) -> BResult<Vec<AdminSourceDto>>;
    async fn set_source_credential(
        &self,
        token: &str,
        id: &str,
        fields: Fields,
    ) -> BResult<AdminSourceDto>;
    async fn clear_source_credential(&self, token: &str, id: &str) -> BResult<AdminSourceDto>;
    async fn test_source(
        &self,
        token: &str,
        id: &str,
        fields: Option<Fields>,
    ) -> BResult<SourceTestDto>;
    async fn set_source_licence(
        &self,
        token: &str,
        id: &str,
        agreement_on_file: bool,
    ) -> BResult<AdminSourceDto>;
    async fn storage_jobs(&self, token: &str) -> BResult<StorageJobsDto>;
    async fn run_eviction(&self, token: &str) -> BResult<EvictionDto>;
    async fn failed_job(&self, token: &str, id: &str, retry: bool) -> BResult<()>;
    async fn notification_defaults(&self, token: &str) -> BResult<NotificationDefaultsDto>;
    async fn brand(&self, token: &str) -> BResult<BrandCardDto>;
    async fn security(&self, token: &str) -> BResult<SecurityDto>;
    async fn rewrap(&self, token: &str) -> BResult<RewrapDto>;
    /// "I have backed up the key" on the overview (gated, OPS-4).
    async fn confirm_key_backup(&self, token: &str) -> BResult<()>;
    /// Maintenance mode (#23): the state, and the gated switch.
    async fn maintenance(&self, token: &str) -> BResult<MaintenanceDto>;
    async fn set_maintenance(&self, token: &str, b: MaintenanceInputDto)
    -> BResult<MaintenanceDto>;
    async fn audit(&self, token: &str, q: AuditQueryDto) -> BResult<AuditPageDto>;

    // the task executor (#34)
    async fn tasks(&self, token: &str) -> BResult<contracts::admin::TasksPageDto>;
    async fn task_dry_run(
        &self,
        token: &str,
        task: &str,
        args: contracts::admin::TaskArgsDto,
    ) -> BResult<contracts::admin::TaskRunDto>;
    async fn task_apply(
        &self,
        token: &str,
        task: &str,
        b: contracts::admin::TaskApplyDto,
    ) -> BResult<contracts::admin::TaskRunDto>;
    async fn task_run(&self, token: &str, id: &str) -> BResult<contracts::admin::TaskRunDto>;
    async fn task_cancel(
        &self,
        token: &str,
        id: &str,
        b: contracts::admin::TaskCancelDto,
    ) -> BResult<contracts::admin::TaskRunDto>;

    // phase 3 (WP3-4): sign-in pages, linked sign-ins, Instance and Sign-in and SSO
    /// The sign-in page: the enabled providers and whether `auto` mode is on (no session).
    async fn sign_in_page(&self) -> BResult<crate::admin_api::SignInPageDto>;
    /// The caller's linked sign-ins (Settings > Account).
    async fn identities(&self, token: &str) -> BResult<Vec<LinkedIdentityDto>>;
    async fn oidc_admin(&self, token: &str) -> BResult<OidcAdminDto>;
    async fn mail(&self, token: &str) -> BResult<MailSettingsDto>;
}
