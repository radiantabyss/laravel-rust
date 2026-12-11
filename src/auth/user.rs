//The User domain of RA auth: /auth/user/*.

use laravel::db::{self, col};
use laravel::http::Response;
use serde_json::{Value, json};

use super::{OptionalUser, User, add_member, create_own_team, device, hooks, is_email, present, present_id, with_token};
use crate::db::{Item, ItemExt};
use crate::input::Input;
use crate::mail;
use crate::response::{error, fail, ok, success};

//the user columns a request may fill
const USER_FIELDS: [&str; 4] = ["username", "email", "password", "name"];

fn subject(template: &str, team_name: &str) -> String {
    template
        .replace("{{app_name}}", &laravel::config().app.name)
        .replace("{{team_name}}", team_name)
}

async fn user_by_email(email: &str) -> laravel::Result<Option<Item>> {
    crate::db::row(db::table("user").filter(col("email").eq(email.trim()))).await
}

//creates a user from request data plus its meta, like User::create() + UserMeta::create()
async fn create_user(input: &Item, extra_meta: &[(String, String)]) -> laravel::Result<Item> {
    let mut user = Item::new();
    for field in USER_FIELDS {
        if let Some(value) = input.get(field).filter(|value| !value.is_null()) {
            user.insert(field.to_owned(), value.clone());
        }
    }
    let password = input.str("password").unwrap_or_default();
    user.insert("password".to_owned(), json!(laravel::hash::make(&password).await?.as_ref()));
    user.insert("uuid".to_owned(), json!(crate::str::uuid()));
    user.insert("type".to_owned(), json!("user"));
    if let Some(email) = input.str("email") {
        user.insert("email".to_owned(), json!(email.trim()));
    }
    let user = crate::db::create_row("user", &user).await?;

    let mut meta: Vec<(String, Value)> = match input.get("meta") {
        Some(Value::Object(meta)) => meta.iter().map(|(key, value)| (key.clone(), value.clone())).collect(),
        _ => Vec::new(),
    };
    for (key, value) in extra_meta {
        meta.retain(|(existing, _)| existing != key);
        meta.push((key.clone(), json!(value)));
    }
    for (key, value) in meta {
        crate::db::save_meta("user_meta", "user_id", user.id(), &key, &value).await?;
    }

    Ok(user)
}

pub async fn register(input: Input) -> laravel::Result<Response> {
    let email = input.str("email").unwrap_or_default();
    let mut errors = Vec::new();
    if email.is_empty() {
        errors.push("Email is required");
    }
    else if !is_email(&email) {
        errors.push("Email is invalid");
    }
    if !input.filled("password") {
        errors.push("Password is required");
    }
    if !errors.is_empty() {
        return error(errors);
    }
    if user_by_email(&email).await?.is_some() {
        return error("A user with this email already exists.");
    }

    let user = create_user(&input.data, &hooks().new_user_meta).await?;
    create_own_team(user.id(), "My Team").await?;

    let config = crate::config();
    let code = if config.activation_required {
        Some(create_code(user.id(), "confirm", 24 * 3600).await?)
    }
    else {
        None
    };

    if config.send_welcome_mail {
        let mut body = format!(r#"<div class="title">Welcome to {}</div>"#, mail::escape(&laravel::config().app.name));
        if let Some(code) = &code {
            body.push_str(&format!(
                r#"<div class="normal-text" style="margin-bottom: 20px;">Click on the button and activate your account!</div>
<div class="text-center"><a href="{}/confirm/{code}" class="btn btn--primary">Activate</a></div>"#,
                config.front_url
            ));
        }
        mail::send(&email, &subject(&config.subject_welcome, ""), &body)?;
    }

    let user = present(user, None).await?;
    success(with_token("item", &user)?)
}

async fn create_code(user_id: i64, kind: &str, seconds: i64) -> laravel::Result<String> {
    let code = crate::str::random(30);
    let mut row = Item::new();
    row.insert("user_id".to_owned(), json!(user_id));
    row.insert("type".to_owned(), json!(kind));
    row.insert("code".to_owned(), json!(code));
    row.insert("expires_at".to_owned(), json!(crate::db::now_plus(seconds)));
    crate::db::create("user_code", &row).await?;
    Ok(code)
}

pub async fn login(input: Input) -> laravel::Result<Response> {
    let email = input.str("email").unwrap_or_default();
    let password = input.str("password").unwrap_or_default();

    let mut errors = Vec::new();
    if email.is_empty() {
        errors.push("Email is required");
    }
    else if !is_email(&email) {
        errors.push("Email is invalid");
    }
    if password.is_empty() {
        errors.push("Password is required");
    }
    if !errors.is_empty() {
        return error(errors);
    }

    let Some(user) = user_by_email(&email).await? else {
        return error("Email and password combination is not valid.");
    };

    let unconfirmed = db::table("user_code")
        .filter(col("user_id").eq(user.id()) & col("type").eq("confirm"))
        .exists()
        .await?;
    if crate::config().activation_required && unconfirmed {
        return error("This account hasn't been activated yet.");
    }
    if !user.truthy("is_active") {
        return error("This account isn't active anymore.");
    }
    let hash = user.str("password").unwrap_or_default();
    if !laravel::hash::check(&password, &hash).await {
        return error("Email and password combination is not valid.");
    }

    let user = present(user, None).await?;
    user.log("login", &crate::db::now(), &device(input.request())).await?;
    success(with_token("item", &user)?)
}

pub async fn forgot_password(input: Input) -> laravel::Result<Response> {
    let email = input.str("email").unwrap_or_default();
    if email.is_empty() {
        return error("Email is required");
    }
    if !is_email(&email) {
        return error("Email is invalid");
    }
    let Some(user) = user_by_email(&email).await? else {
        return error("User not found.");
    };

    let code = create_code(user.id(), "reset_password", 20 * 60).await?;

    let config = crate::config();
    let body = format!(
        r#"<div class="title">Seems like you forgot your password</div>
<div class="normal-text" style="margin-bottom: 20px;">Click on the button below and reset it.</div>
<div class="text-center"><a href="{}/reset-password/{code}" class="btn btn--primary">Reset Password</a></div>"#,
        config.front_url
    );
    mail::send(&user.str("email").unwrap_or(email), &subject(&config.subject_forgot_password, ""), &body)?;

    ok()
}

pub async fn reset_password(input: Input) -> laravel::Result<Response> {
    let code = input.str("code").unwrap_or_default();
    let password = input.str("password").unwrap_or_default();

    let mut errors = Vec::new();
    if code.is_empty() {
        errors.push("Reset Code is required");
    }
    if password.is_empty() {
        errors.push("Password is required");
    }
    if !errors.is_empty() {
        return error(errors);
    }

    let row = crate::db::row(
        db::table("user_code")
            .filter(col("type").eq("reset_password") & col("code").eq(code.as_str()) & col("expires_at").ge(crate::db::now())),
    )
    .await?;
    let Some(row) = row else {
        return error("Reset Code combination is invalid or has expired.");
    };
    let user_id = row.i64("user_id").unwrap_or_default();
    if crate::db::find("user", user_id).await?.is_none() {
        return error("Reset Code combination is invalid or has expired.");
    }

    let hash = laravel::hash::make(&password).await?;
    let mut changes = Item::new();
    changes.insert("password".to_owned(), json!(hash.as_ref()));
    crate::db::update(db::table("user").filter(col("id").eq(user_id)), &changes).await?;

    let user = present_id(user_id, None).await?;
    db::table("user_code").filter(col("id").eq(row.id())).delete().await?;
    user.log("reset_password", "Reset password", &device(input.request())).await?;

    success(with_token("item", &user)?)
}

pub async fn confirm(input: Input) -> laravel::Result<Response> {
    let id = input.i64("id");
    let code = input.str("code").unwrap_or_default();

    let mut errors = Vec::new();
    if id.is_none() {
        errors.push("ID is required");
    }
    if code.is_empty() {
        errors.push("Code is required");
    }
    if !errors.is_empty() {
        return error(errors);
    }
    let id = id.unwrap_or_default();

    if crate::db::find("user", id).await?.is_none() {
        return error("User has been activated or doesn't exist.");
    }
    let row = crate::db::row(db::table("user_code").filter(col("user_id").eq(id) & col("type").eq("confirm"))).await?;
    let Some(row) = row else {
        return error("User has been activated or doesn't exist.");
    };
    if row.str("code").unwrap_or_default() != code {
        return error("Code is not valid.");
    }
    if row.str("expires_at").unwrap_or_default() < crate::db::now() {
        return error("Code has expired.");
    }

    db::table("user_code").filter(col("user_id").eq(id) & col("type").eq("confirm")).delete().await?;

    let user = present_id(id, None).await?;
    user.log("confirmed_account", "Confirmed account", &device(input.request())).await?;
    success(with_token("item", &user)?)
}

pub async fn accept_invite(OptionalUser(logged): OptionalUser, input: Input) -> laravel::Result<Response> {
    let code = input.str("code").unwrap_or_default();

    let invite = crate::db::row(
        db::table("team_invite").filter(col("code").eq(code.as_str()) & col("expires_at").ge(crate::db::now())),
    )
    .await?;
    let Some(invite) = invite else {
        return error("Invite code is invalid or has expired.");
    };
    let invite_email = invite.str("email").unwrap_or_default();

    let user = match &logged {
        Some(logged) => {
            if code.is_empty() {
                return error("Code is required");
            }
            if invite_email != logged.email() {
                return error("Email is incorrect.");
            }
            crate::db::find("user", logged.id()).await?.ok_or_else(|| fail("User not found."))?
        }
        None => {
            let email = input.str("email").unwrap_or_default();
            let mut errors = Vec::new();
            if email.is_empty() {
                errors.push("Email is required");
            }
            else if !is_email(&email) {
                errors.push("Email is invalid");
            }
            if !input.filled("password") {
                errors.push("Password is required");
            }
            if code.is_empty() {
                errors.push("Code is required");
            }
            if !errors.is_empty() {
                return error(errors);
            }
            if user_by_email(&email).await?.is_some() {
                return error("A user with this email already exists.");
            }
            if invite_email != email {
                return error("Email is incorrect.");
            }
            create_user(&input.data, &hooks().new_user_meta).await?
        }
    };

    let team_id = invite.i64("team_id").unwrap_or_default();
    add_member(team_id, user.id(), &invite.str("role").unwrap_or_default()).await?;

    let user = present(user, Some(team_id)).await?;
    let response = with_token("item", &user)?;
    user.log("joined_team", &format!("Joined team {team_id}"), &device(input.request())).await?;

    if let Some(team_joined) = hooks().team_joined {
        team_joined(team_id, user.id()).await?;
    }

    db::table("team_invite").filter(col("id").eq(invite.id())).delete().await?;

    success(response)
}

pub async fn get(User(user): User) -> laravel::Result<Response> {
    success(json!({ "item": user.item }))
}

pub async fn patch(User(user): User, input: Input) -> laravel::Result<Response> {
    let data = &input.data;

    //validate
    if let Some(email) = data.str("email")
        && email != user.email() && user_by_email(&email).await?.is_some() {
            return error("An user with this email already exists.");
        }
    let row = crate::db::find("user", user.id()).await?.ok_or_else(|| fail("User not found."))?;
    if data.has("password") {
        let current = data.str("current_password").unwrap_or_default();
        let hash = row.str("password").unwrap_or_default();
        if !laravel::hash::check(&current, &hash).await {
            return error("Current password is incorrect.");
        }
    }

    //transform: only the allowed fields and meta
    let mut changes = Item::new();
    for field in ["username", "email", "name"] {
        if let Some(value) = data.get(field) {
            changes.insert(field.to_owned(), value.clone());
        }
    }
    if let Some(password) = data.str("password") {
        changes.insert("password".to_owned(), json!(laravel::hash::make(&password).await?.as_ref()));
    }

    let hooks = hooks();
    let mut meta = Item::new();
    if let Some(Value::Object(sent)) = data.get("meta") {
        for (key, value) in sent {
            if hooks.user_meta_fields.iter().any(|field| field == key) {
                meta.insert(key.clone(), value.clone());
            }
        }
    }
    if let Some(transform) = hooks.transform_user_meta {
        transform(&mut meta);
    }

    if !changes.is_empty() {
        crate::db::update(db::table("user").filter(col("id").eq(user.id())), &changes).await?;
    }
    for (key, value) in &meta {
        crate::db::save_meta("user_meta", "user_id", user.id(), key, value).await?;
    }

    let item = present_id(user.id(), Some(user.team_id())).await?;
    success(json!({ "item": item.item }))
}

pub async fn upload_profile_image(User(user): User, input: Input) -> laravel::Result<Response> {
    let file = input.file().await?;
    crate::upload::validate_image(file.as_ref())?;
    let Some(file) = file else {
        return error("Image is required");
    };

    let path = crate::upload::store_image(&file, &format!("user-profile-images/{}", user.id()), 6, 300).await?;
    success(json!({ "path": path }))
}
