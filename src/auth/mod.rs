//RA auth: users in teams with roles, logged in by a jwt sent with every request.
//
//set_user (global middleware) reads the jwt, loads the user and their team, and puts an
//AuthUser in the request. The active team defaults to the jwt's team; a request may act as
//another team the user belongs to with `active_team_id` (query) or `X-Team-Id` (header), so a
//device can switch team without a new token. Handlers take `User` (logged) or `OptionalUser`.

pub mod jwt;
mod routes;
pub mod team;
pub mod user;

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use laravel::axum::extract::FromRequestParts;
use laravel::axum::http::request::Parts;
use laravel::db::{self, col};
use laravel::http::{Next, Request, Response, middleware};
use serde_json::{Value, json};

use crate::db::{Item, ItemExt};
use crate::response::{error, fail};

pub use routes::routes;

//--- the logged user ---------------------------------------------------------------------

//the presented user: user columns (no password/timestamps), `meta`, and `team` (the active
//team with the user's `role` in it and the team's `meta`)
#[derive(Clone, Debug)]
pub struct AuthUser {
    pub item: Item,
}

impl AuthUser {
    pub fn id(&self) -> i64 {
        self.item.id()
    }

    pub fn uuid(&self) -> String {
        self.item.str("uuid").unwrap_or_default()
    }

    pub fn email(&self) -> String {
        self.item.str("email").unwrap_or_default()
    }

    pub fn team(&self) -> Item {
        match self.item.get("team") {
            Some(Value::Object(team)) => team.clone(),
            _ => Item::new(),
        }
    }

    pub fn team_id(&self) -> i64 {
        self.team().id()
    }

    pub fn role(&self) -> String {
        self.team().str("role").unwrap_or_default()
    }

    pub fn has_role(&self, roles: &[&str]) -> bool {
        roles.contains(&self.role().as_str())
    }

    //a new jwt for this user and their active team
    pub fn token(&self) -> laravel::Result<String> {
        jwt::generate(&json!({
            "id": self.id(),
            "uuid": self.uuid(),
            "team_id": self.team_id(),
        }))
    }

    //records an event in user_log, like User::log()
    pub async fn log(&self, kind: &str, message: &str, device: &str) -> laravel::Result<()> {
        let mut row = Item::new();
        row.insert("team_id".to_owned(), json!(self.team_id()));
        row.insert("user_id".to_owned(), json!(self.id()));
        row.insert("type".to_owned(), json!(kind));
        row.insert("message".to_owned(), json!(crate::str::limit(message, 500)));
        row.insert("device".to_owned(), json!(crate::str::limit(device, 500)));
        crate::db::create("user_log", &row).await?;
        Ok(())
    }
}

//the logged user; a guest gets "Not logged."
pub struct User(pub AuthUser);

//the logged user, if any
pub struct OptionalUser(pub Option<AuthUser>);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Self> {
        match parts.extensions.get::<AuthUser>() {
            Some(user) => Ok(Self(user.clone())),
            None => Err(fail("Not logged.")),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for OptionalUser {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Self> {
        Ok(Self(parts.extensions.get::<AuthUser>().cloned()))
    }
}

//--- presenting --------------------------------------------------------------------------

//the user presenter: meta loaded, password and timestamps removed, the requested team (when
//the user is in it) or else their first team, with role and meta
pub async fn present(mut user: Item, team_id: Option<i64>) -> laravel::Result<AuthUser> {
    crate::db::load_meta(&mut user, "user_meta", "user_id", &[]).await?;
    crate::db::hide(&mut user, &["password", "created_at", "updated_at"]);
    crate::db::cast_bool(&mut user, &["is_active"]);

    let mut team = None;
    if let Some(team_id) = team_id {
        team = membership(user.id(), Some(team_id)).await?;
    }
    if team.is_none() {
        team = membership(user.id(), None).await?;
    }
    if let Some(team) = team.as_mut() {
        crate::db::load_meta(team, "team_meta", "team_id", &[]).await?;
    }

    user.insert("team".to_owned(), team.map_or(Value::Null, Value::Object));
    Ok(AuthUser { item: user })
}

//the user's team with their role in it: the given one, or (none given) their first
pub async fn membership(user_id: i64, team_id: Option<i64>) -> laravel::Result<Option<Item>> {
    crate::db::row(
        db::table("team")
            .select(["team.*", "team_member.role"])
            .join("team_member", col("team_member.team_id").eq(col("team.id")))
            .filter(col("team_member.user_id").eq(user_id))
            .filter(team_id.map(|team_id| col("team.id").eq(team_id)))
            .order_by("team.id"),
    )
    .await
}

pub async fn present_id(user_id: i64, team_id: Option<i64>) -> laravel::Result<AuthUser> {
    let user = crate::db::find("user", user_id).await?.ok_or_else(|| fail("User not found."))?;
    present(user, team_id).await
}

//{item, jwt_token} or {user, jwt_token}, the answer of every action that logs someone in
pub fn with_token(key: &str, user: &AuthUser) -> laravel::Result<Value> {
    let mut response = Item::new();
    response.insert(key.to_owned(), Value::Object(user.item.clone()));
    response.insert("jwt_token".to_owned(), Value::String(user.token()?));
    Ok(Value::Object(response))
}

//--- middleware --------------------------------------------------------------------------

#[middleware]
pub async fn set_user(mut request: Request, next: Next) -> laravel::Result<Response> {
    if let Some(user) = resolve(&request).await? {
        request.extensions_mut().insert(user);
    }
    Ok(next.run(request).await)
}

async fn resolve(request: &Request) -> laravel::Result<Option<AuthUser>> {
    let query = request.uri().query().map(crate::input::parse_query).unwrap_or_default();

    let token = query.str(&crate::config().jwt_input).or_else(|| request.bearer_token().map(str::to_owned));
    let Some(token) = token.filter(|token| !token.is_empty()) else {
        return Ok(None);
    };
    let Some(payload) = jwt::validate(&token) else {
        return Ok(None);
    };

    let id = crate::db::int(payload.get("id")).unwrap_or_default();
    let uuid = crate::db::text(payload.get("uuid")).unwrap_or_default();
    let user = crate::db::row(db::table("user").filter(col("id").eq(id) & col("uuid").eq(uuid))).await?;
    let Some(user) = user else {
        return Ok(None);
    };

    let team_id = crate::db::int(payload.get("team_id"));
    let mut user = present(user, team_id).await?;
    if user.team().is_empty() {
        return Ok(None);
    }

    //the device's active team, when the user is a member of it
    let active = query
        .i64("active_team_id")
        .or_else(|| request.header("x-team-id").and_then(|value| value.trim().parse().ok()));
    if let Some(active) = active.filter(|active| *active != user.team_id())
        && let Some(mut team) = membership(user.id(), Some(active)).await? {
            crate::db::load_meta(&mut team, "team_meta", "team_id", &[]).await?;
            user.item.insert("team".to_owned(), Value::Object(team));
        }

    Ok(Some(user))
}

#[middleware]
pub async fn logged(request: Request, next: Next) -> laravel::Result<Response> {
    if request.extension::<AuthUser>().is_none() {
        return error("Not logged.");
    }
    Ok(next.run(request).await)
}

#[middleware]
pub async fn not_logged(request: Request, next: Next) -> laravel::Result<Response> {
    if request.extension::<AuthUser>().is_some() {
        return error("Logged users are not allowed.");
    }
    Ok(next.run(request).await)
}

//the user's role in their active team is one of `roles` ("owner|admin")
#[middleware]
pub async fn team_role(request: Request, next: Next, roles: &'static str) -> laravel::Result<Response> {
    let allowed = request
        .extension::<AuthUser>()
        .is_some_and(|user| roles.split('|').any(|role| role == user.role()));
    if !allowed {
        return error("Not allowed.");
    }
    Ok(next.run(request).await)
}

//--- app hooks ---------------------------------------------------------------------------

pub type HookFuture = Pin<Box<dyn Future<Output = laravel::Result<()>> + Send>>;

//what an app changes about the auth domains, set once in src/app.rs with set_hooks()
#[derive(Clone)]
pub struct Hooks {
    //meta every new account starts with, e.g. ("dark_mode", "1")
    pub new_user_meta: Vec<(String, String)>,
    //the user meta /auth/user/patch may change
    pub user_meta_fields: Vec<String>,
    //runs on the patched user meta before it's saved, e.g. to clamp a value
    pub transform_user_meta: Option<fn(&mut Item)>,
    //a user joined a team (accepted an invite): (team_id, user_id)
    pub team_joined: Option<fn(i64, i64) -> HookFuture>,
    //a user left a team or was removed from it: (team_id, user_id)
    pub member_removed: Option<fn(i64, i64) -> HookFuture>,
    //a team meta value was created or changed: (team_id, key)
    pub team_meta_saved: Option<fn(i64, String) -> HookFuture>,
}

impl Default for Hooks {
    fn default() -> Self {
        Self {
            new_user_meta: Vec::new(),
            user_meta_fields: ["first_name", "last_name", "profile_image_path", "dark_mode", "lang"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            transform_user_meta: None,
            team_joined: None,
            member_removed: None,
            team_meta_saved: None,
        }
    }
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

pub fn set_hooks(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn hooks() -> Hooks {
    HOOKS.get().cloned().unwrap_or_default()
}

//--- shared ------------------------------------------------------------------------------

//a new team owned by the user, like the "My Team" every account gets
pub async fn create_own_team(user_id: i64, name: &str) -> laravel::Result<i64> {
    let mut team = Item::new();
    team.insert("uuid".to_owned(), json!(crate::str::uuid()));
    team.insert("created_by".to_owned(), json!(user_id));
    team.insert("name".to_owned(), json!(name));
    let team_id = crate::db::create("team", &team).await?;

    add_member(team_id, user_id, "owner").await?;
    Ok(team_id)
}

pub async fn add_member(team_id: i64, user_id: i64, role: &str) -> laravel::Result<i64> {
    let mut member = Item::new();
    member.insert("team_id".to_owned(), json!(team_id));
    member.insert("user_id".to_owned(), json!(user_id));
    member.insert("role".to_owned(), json!(role));
    crate::db::create("team_member", &member).await
}

//a simple email check, like Laravel's `email` rule for everyday addresses
pub fn is_email(value: &str) -> bool {
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| regex::Regex::new(r"^[^@\s]+@[^@\s]+\.[^@\s]+$").unwrap_or_else(|_| unreachable!()))
        .is_match(value.trim())
}

//the user agent, for user_log's device
pub fn device(request: &Request) -> String {
    request.header("user-agent").unwrap_or_default().to_owned()
}
