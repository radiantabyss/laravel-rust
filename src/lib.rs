//RadiantAbyss stack for Laravel Rust. Register RaServiceProvider in src/app.rs and call
//ra::auth::routes() from a route file; handlers answer with ra::success()/ra::error().

pub mod auth;
pub mod db;
pub mod input;
pub mod mail;
pub mod response;
pub mod str;
pub mod upload;

use laravel::config::{Config, Env, Section};
use laravel::config::mail::MailerConfig;
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

pub use input::Input;
pub use response::{Errors, Fail, error, error_with_status, fail, ok, success};

laravel::db::migrations!(fn migrations = "database/migrations");

//the RA settings every app shares, read from .env
#[derive(Clone, Section)]
pub struct RaConfig {
    //the query param the jwt comes in
    #[env("JWT_INPUT", default = "jwt_token")]
    pub jwt_input: String,
    #[env("JWT_SECRET", default = "")]
    pub jwt_secret: String,
    #[env("FRONT_URL", default = "")]
    pub front_url: String,
    #[env("BACK_URL", default = "")]
    pub back_url: String,
    #[env("UPLOADS_URL", default = "")]
    pub uploads_url: String,
    //where uploads are written, relative to the app's directory unless absolute. Under
    //public/ they're served at /uploads like PHP's public/uploads.
    #[env("UPLOADS_PATH", default = "public/uploads")]
    pub uploads_path: String,
    #[env("RA_AUTH_SEND_WELCOME_MAIL", default = true)]
    pub send_welcome_mail: bool,
    #[env("RA_AUTH_ACTIVATION_REQUIRED", default = false)]
    pub activation_required: bool,
    //roles an owner may give: invites, role changes, members that may be removed
    #[env("RA_AUTH_TEAM_ROLES", default = "admin,member")]
    pub team_roles: String,
    #[env("RA_AUTH_MAIL_SUBJECT_WELCOME", default = "Welcome to {{app_name}}")]
    pub subject_welcome: String,
    #[env("RA_AUTH_MAIL_SUBJECT_FORGOT_PASSWORD", default = "Reset your password - {{app_name}}")]
    pub subject_forgot_password: String,
    #[env("RA_AUTH_MAIL_SUBJECT_INVITE", default = "You have been invited to join {{team_name}} - {{app_name}}")]
    pub subject_invite: String,
}

impl RaConfig {
    pub fn team_roles(&self) -> Vec<String> {
        self.team_roles.split(',').map(|role| role.trim().to_owned()).filter(|role| !role.is_empty()).collect()
    }
}

pub fn config() -> RaConfig {
    laravel::config().section::<RaConfig>().clone()
}

pub struct RaServiceProvider;

impl ServiceProvider for RaServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        config.mail.add_mailer("mailgun", MailerConfig::custom("mailgun"));
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());

        //a validator's `?` renders as {success: false, errors: [...]}
        let errors = app.errors();
        errors.dont_report::<Fail>();
        errors.render(|error: &Fail, _request, status| Some(error.0.clone().into_response_with(status)));

        //every request: the user behind the jwt, if any
        app.middleware().append(auth::set_user);

        app.mail().extend("mailgun", async |app, _mailer| {
            Ok(mail::MailgunTransport {
                config: app.config().section::<mail::MailgunConfig>().clone(),
            })
        });
    }

    async fn boot(&self, _app: &Container) -> laravel::Result<()> {
        Ok(())
    }
}
