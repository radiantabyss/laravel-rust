//The Team domain of RA auth: /auth/team/*.

use laravel::db::{self, col};
use laravel::http::Response;
use laravel::prelude::Params;
use serde_json::{Value, json};

use super::{AuthUser, User, create_own_team, hooks, present, with_token};
use crate::db::{Item, ItemExt};
use crate::input::Input;
use crate::mail;
use crate::response::{error, fail, ok, success};

//a team with the given meta keys loaded (all of them when empty)
async fn team(team_id: i64, meta: &[&str]) -> laravel::Result<Option<Item>> {
    let Some(mut team) = crate::db::find("team", team_id).await? else {
        return Ok(None);
    };
    crate::db::load_meta(&mut team, "team_meta", "team_id", meta).await?;
    Ok(Some(team))
}

async fn is_member(team_id: i64, user_id: i64) -> laravel::Result<bool> {
    db::table("team_member")
        .filter(col("team_id").eq(team_id) & col("user_id").eq(user_id))
        .exists()
        .await
}

//saves team meta, telling the app about each value that changed
async fn save_meta(team_id: i64, meta: &Item) -> laravel::Result<()> {
    let team_meta_saved = hooks().team_meta_saved;
    for (key, value) in meta {
        let changed = crate::db::save_meta("team_meta", "team_id", team_id, key, value).await?;
        if changed
            && let Some(team_meta_saved) = team_meta_saved {
                team_meta_saved(team_id, key.clone()).await?;
            }
    }
    Ok(())
}

fn sent_meta(input: &Input) -> Item {
    match input.get("meta") {
        Some(Value::Object(meta)) => meta.clone(),
        _ => Item::new(),
    }
}

//the members of teams, each with its user (id, email, name, meta.profile_image_path)
pub async fn members(team_ids: &[i64], columns: &[&str]) -> laravel::Result<Vec<Item>> {
    if team_ids.is_empty() {
        return Ok(Vec::new());
    }
    let members = crate::db::rows(
        db::table("team_member")
            .select(columns.to_vec())
            .filter(col("team_id").is_in(team_ids.to_vec()))
            .order_by("id"),
    )
    .await?;
    attach_users(members).await
}

async fn attach_users(mut members: Vec<Item>) -> laravel::Result<Vec<Item>> {
    let user_ids = crate::db::pluck_i64(&members, "user_id");
    let mut users = if user_ids.is_empty() {
        Vec::new()
    }
    else {
        crate::db::rows(db::table("user").select(["id", "email", "name"]).filter(col("id").is_in(user_ids))).await?
    };
    crate::db::load_meta_for_many(&mut users, "user_meta", "user_id", &["profile_image_path"]).await?;
    let users = crate::db::key_by(users, "id");

    for member in &mut members {
        let user = member.i64("user_id").and_then(|id| users.get(&id).cloned());
        member.insert("user".to_owned(), user.map_or(Value::Null, Value::Object));
    }
    Ok(members)
}

async fn invites(team_ids: &[i64]) -> laravel::Result<Vec<Item>> {
    if team_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut invites = crate::db::rows(db::table("team_invite").filter(col("team_id").is_in(team_ids.to_vec())).order_by("id")).await?;
    crate::db::hide_many(&mut invites, &["code"]);
    Ok(invites)
}

//switches away from a team the user no longer belongs to: their first team, or a new one
async fn handle_current_team(user: &AuthUser, team_id: i64) -> laravel::Result<Value> {
    if user.team_id() != team_id {
        return Ok(Value::Null);
    }

    let next: Option<i64> = db::table("team_member").filter(col("user_id").eq(user.id())).order_by("id").value("team_id").await?;
    let next = match next {
        Some(next) => next,
        None => create_own_team(user.id(), "My Team").await?,
    };

    let user = super::present_id(user.id(), Some(next)).await?;
    with_token("user", &user)
}

//--- logged ------------------------------------------------------------------------------

pub async fn list(User(user): User) -> laravel::Result<Response> {
    let mut items = crate::db::rows(
        db::table("team")
            .select(["team.*", "team_member.role", "team_member.created_at as joined_at"])
            .left_join("team_member", col("team_member.team_id").eq(col("team.id")))
            .filter(col("team_member.user_id").eq(user.id()))
            .order_by("team.id"),
    )
    .await?;
    crate::db::load_meta_for_many(&mut items, "team_meta", "team_id", &["image_path"]).await?;

    //each team's members and pending invites, so a team card needs no other request
    let team_ids = crate::db::pluck_ids(&items);
    let mut members = crate::db::group_by(members(&team_ids, &["id", "team_id", "user_id", "role", "created_at"]).await?, "team_id");
    let mut invites = crate::db::group_by(invites(&team_ids).await?, "team_id");
    for item in &mut items {
        let id = item.id();
        item.insert("members".to_owned(), json!(members.remove(&id).unwrap_or_default()));
        item.insert("invites".to_owned(), json!(invites.remove(&id).unwrap_or_default()));
    }

    success(json!({ "items": items }))
}

pub async fn create(User(user): User, input: Input) -> laravel::Result<Response> {
    if !input.filled("name") {
        return error("Name is required");
    }
    let image = input.image().await?;
    if image.is_some() {
        crate::upload::validate_image(image.as_ref())?;
    }

    let mut meta = sent_meta(&input);
    if let Some(image) = &image {
        //kept as PHP stored it: under the creator's folder, without a leading slash
        let path = crate::upload::store_image(image, &user.id().to_string(), 6, 300).await?;
        meta.insert("image_path".to_owned(), json!(path.trim_start_matches('/')));
    }

    let mut row = Item::new();
    row.insert("uuid".to_owned(), json!(crate::str::uuid()));
    row.insert("created_by".to_owned(), json!(user.id()));
    row.insert("name".to_owned(), json!(input.str("name")));
    let team_id = crate::db::create("team", &row).await?;
    for (key, value) in &meta {
        crate::db::save_meta("team_meta", "team_id", team_id, key, value).await?;
    }
    super::add_member(team_id, user.id(), "owner").await?;

    let item = team(team_id, &["image_path"]).await?;
    let user = super::present_id(user.id(), Some(team_id)).await?;
    success(json!({
        "item": item,
        "user": user.item,
        "jwt_token": user.token()?,
    }))
}

pub async fn single(User(user): User, Params(team_id): Params<i64>) -> laravel::Result<Response> {
    if !is_member(team_id, user.id()).await? {
        return error("Team not found.");
    }
    let Some(item) = team(team_id, &["image_path"]).await? else {
        return error("Team not found.");
    };
    success(json!({ "item": item }))
}

pub async fn switch(User(user): User, Params(team_id): Params<i64>) -> laravel::Result<Response> {
    if crate::db::find("team", team_id).await?.is_none() || !is_member(team_id, user.id()).await? {
        return error("Team not found.");
    }
    let user = present(user.item.clone(), Some(team_id)).await?;
    success(with_token("user", &user)?)
}

pub async fn leave(User(user): User, Params(team_id): Params<i64>) -> laravel::Result<Response> {
    if crate::db::find("team", team_id).await?.is_none() {
        return error("Team not found.");
    }

    db::table("team_member")
        .filter(col("team_id").eq(team_id) & col("user_id").eq(user.id()))
        .delete()
        .await?;

    let response = handle_current_team(&user, team_id).await?;

    if let Some(member_removed) = hooks().member_removed {
        member_removed(team_id, user.id()).await?;
    }

    success(response)
}

//--- owner -------------------------------------------------------------------------------

pub async fn edit(User(user): User, Params(team_id): Params<i64>) -> laravel::Result<Response> {
    if !is_member(team_id, user.id()).await? {
        return error("Team not found.");
    }
    let Some(item) = team(team_id, &[]).await? else {
        return error("Team not found.");
    };
    success(json!({ "item": item }))
}

//update and patch: the team's name, its meta and an optional image
async fn save(team_id: i64, input: &Input, meta_fields: Option<&[&str]>) -> laravel::Result<Response> {
    let image = input.image().await?;
    if image.is_some() {
        crate::upload::validate_image(image.as_ref())?;
    }

    let mut meta = sent_meta(input);
    if let Some(fields) = meta_fields {
        meta.retain(|key, _| fields.contains(&key.as_str()));
    }
    if let Some(image) = &image {
        let path = crate::upload::store_image(image, &format!("user-team-images/{team_id}"), 6, 300).await?;
        meta.insert("image_path".to_owned(), json!(path));
    }

    if let Some(name) = input.get("name") {
        let mut changes = Item::new();
        changes.insert("name".to_owned(), name.clone());
        crate::db::update(db::table("team").filter(col("id").eq(team_id)), &changes).await?;
    }
    save_meta(team_id, &meta).await?;

    let item = team(team_id, &["image_path"]).await?;
    success(json!({ "item": item }))
}

pub async fn update(Params(team_id): Params<i64>, input: Input) -> laravel::Result<Response> {
    if crate::db::find("team", team_id).await?.is_none() {
        return error("Team not found.");
    }
    if !input.filled("name") {
        return error("Name is required");
    }
    save(team_id, &input, None).await
}

pub async fn patch(Params(team_id): Params<i64>, input: Input) -> laravel::Result<Response> {
    if crate::db::find("team", team_id).await?.is_none() {
        return error("Team not found.");
    }
    save(team_id, &input, Some(&["image_path"])).await
}

pub async fn delete(User(user): User, Params(team_id): Params<i64>) -> laravel::Result<Response> {
    if crate::db::find("team", team_id).await?.is_none() {
        return error("Team not found.");
    }

    db::table("team_meta").filter(col("team_id").eq(team_id)).delete().await?;
    let member_ids: Vec<i64> = db::table("team_member").filter(col("team_id").eq(team_id)).pluck("user_id").await?;
    db::table("team_member").filter(col("team_id").eq(team_id)).delete().await?;
    db::table("team").filter(col("id").eq(team_id)).delete().await?;

    if let Some(member_removed) = hooks().member_removed {
        for member_id in member_ids {
            member_removed(team_id, member_id).await?;
        }
    }

    success(handle_current_team(&user, team_id).await?)
}

pub async fn upload_image(Params(team_id): Params<i64>, input: Input) -> laravel::Result<Response> {
    let file = input.file().await?;
    crate::upload::validate_image(file.as_ref())?;
    let Some(file) = file else {
        return error("Image is required");
    };
    let path = crate::upload::store_image(&file, &format!("user-team-images/{team_id}"), 5, 300).await?;
    success(json!({ "path": path }))
}

pub async fn change_role(Params(team_id): Params<i64>, input: Input) -> laravel::Result<Response> {
    let id = input.i64("id");
    let role = input.str("role").unwrap_or_default();

    let mut errors = Vec::new();
    if id.is_none() {
        errors.push("ID is required");
    }
    if role.is_empty() {
        errors.push("Role is required");
    }
    if !errors.is_empty() {
        return error(errors);
    }
    let id = id.unwrap_or_default();

    let found = db::table("team_member")
        .filter(col("id").eq(id) & col("team_id").eq(team_id) & col("role").ne("owner"))
        .exists()
        .await?;
    if !found {
        return error("Team Member not found.");
    }

    let mut changes = Item::new();
    changes.insert("role".to_owned(), json!(role));
    crate::db::update(db::table("team_member").filter(col("id").eq(id)), &changes).await?;
    ok()
}

pub async fn list_members(Params(team_id): Params<i64>, input: Input) -> laravel::Result<Response> {
    let per_page = input.i64("per_page").filter(|per_page| *per_page > 0).unwrap_or(25) as u64;
    let page = input.i64("page").filter(|page| *page > 0).unwrap_or(1) as u64;

    let query = db::table("team_member").filter(col("team_id").eq(team_id));
    let total = query.clone().count().await?;
    let items = crate::db::rows(
        query
            .select(["id", "user_id", "role", "created_at"])
            .order_by("id")
            .for_page(page, per_page),
    )
    .await?;
    let items = attach_users(items).await?;
    let pages = total.div_ceil(per_page).max(1);

    success(json!({
        "items": items,
        "total": total,
        "pages": pages,
        "invites": invites(&[team_id]).await?,
    }))
}

fn emails(text: &str) -> Vec<String> {
    let pattern = regex::Regex::new(r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}").unwrap_or_else(|_| unreachable!());
    let mut emails: Vec<String> = Vec::new();
    for found in pattern.find_iter(text) {
        let email = found.as_str().to_owned();
        if !emails.contains(&email) {
            emails.push(email);
        }
    }
    emails
}

fn send_invite(team: &Item, invite: &Item, code: &str) -> laravel::Result<()> {
    let config = crate::config();
    let team_name = team.str("name").unwrap_or_default();
    let email = invite.str("email").unwrap_or_default();
    let body = format!(
        r#"<div class="title">You have been invited to join <b>{team}</b> on {app}</div>
<div class="normal-text" style="margin-bottom: 20px;">Click on the button to accept the invitation!</div>
<div class="text-center"><a href="{front}/accept-invite?code={code}&email={email}" class="btn btn--primary">Join {team}</a></div>"#,
        team = mail::escape(&team_name),
        app = mail::escape(&laravel::config().app.name),
        front = config.front_url,
    );
    let subject = config
        .subject_invite
        .replace("{{app_name}}", &laravel::config().app.name)
        .replace("{{team_name}}", &team_name);
    mail::send(&email, &subject, &body)
}

pub async fn invite(Params(team_id): Params<i64>, input: Input) -> laravel::Result<Response> {
    let text = input.str("emails").unwrap_or_default();
    let role = input.str("role").unwrap_or_default();

    let mut errors = Vec::new();
    if text.is_empty() {
        errors.push("Emails are required.");
    }
    if role.is_empty() {
        errors.push("Role is required.");
    }
    if !errors.is_empty() {
        return error(errors);
    }
    if !crate::config().team_roles().contains(&role) {
        return error("Role is invalid.");
    }
    let emails = emails(&text);
    if emails.is_empty() {
        return error("No valid emails were found.");
    }

    let team = crate::db::find("team", team_id).await?.ok_or_else(|| fail("Team not found."))?;

    //skip people already in the team or already invited
    let members: Vec<String> = db::table("team_member")
        .join("user", col("user.id").eq(col("team_member.user_id")))
        .filter(col("team_member.team_id").eq(team_id) & col("user.email").is_in(emails.clone()))
        .pluck("user.email")
        .await?;
    let invited: Vec<String> = db::table("team_invite")
        .filter(col("team_id").eq(team_id) & col("email").is_in(emails.clone()))
        .pluck("email")
        .await?;

    let mut created = Vec::new();
    for email in emails {
        if members.contains(&email) || invited.contains(&email) {
            continue;
        }
        let code = crate::str::random(30);
        let mut row = Item::new();
        row.insert("team_id".to_owned(), json!(team_id));
        row.insert("email".to_owned(), json!(email));
        row.insert("role".to_owned(), json!(role));
        row.insert("code".to_owned(), json!(code));
        row.insert("expires_at".to_owned(), json!(crate::db::now_plus(2 * 3600)));
        let mut invite = crate::db::create_row("team_invite", &row).await?;
        send_invite(&team, &invite, &code)?;
        crate::db::hide(&mut invite, &["code"]);
        created.push(invite);
    }

    success(json!({ "invites": created }))
}

pub async fn resend_invite(Params((_team_id, invite_id)): Params<(i64, i64)>) -> laravel::Result<Response> {
    let code = crate::str::random(30);
    let mut changes = Item::new();
    changes.insert("code".to_owned(), json!(code));
    changes.insert("expires_at".to_owned(), json!(crate::db::now_plus(2 * 3600)));
    crate::db::update(db::table("team_invite").filter(col("id").eq(invite_id)), &changes).await?;

    let Some(mut invite) = crate::db::find("team_invite", invite_id).await? else {
        return error("Invite not found.");
    };
    let team = crate::db::find("team", invite.i64("team_id").unwrap_or_default()).await?.unwrap_or_default();
    send_invite(&team, &invite, &code)?;

    crate::db::hide(&mut invite, &["code"]);
    invite.insert("team".to_owned(), Value::Object(team));
    success(json!({ "invite": invite }))
}

pub async fn delete_invite(Params((_team_id, id)): Params<(i64, i64)>) -> laravel::Result<Response> {
    if crate::db::find("team_invite", id).await?.is_none() {
        return error("Invite not found.");
    }
    db::table("team_invite").filter(col("id").eq(id)).delete().await?;
    ok()
}

//--- owner or admin ----------------------------------------------------------------------

pub async fn delete_member(Params((team_id, id)): Params<(i64, i64)>) -> laravel::Result<Response> {
    let Some(member) = crate::db::find("team_member", id).await? else {
        return error("Team Member not found.");
    };
    let role = member.str("role").unwrap_or_default();
    if !crate::config().team_roles().contains(&role) {
        return error("This member can't be deleted.");
    }
    let user_id = member.i64("user_id").unwrap_or_default();

    if let Some(member_removed) = hooks().member_removed {
        member_removed(team_id, user_id).await?;
    }

    //a user always belongs to some team
    let elsewhere = db::table("team_member")
        .filter(col("user_id").eq(user_id) & col("team_id").ne(team_id))
        .exists()
        .await?;
    if !elsewhere {
        create_own_team(user_id, "My Team").await?;
    }

    db::table("team_member").filter(col("id").eq(id)).delete().await?;
    ok()
}
