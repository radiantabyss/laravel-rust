# ra-laravel-rust

The RadiantAbyss stack for [Laravel Rust](https://crates.io/crates/laravel-rust): the
pieces every RA backend shares, ported from the PHP packages so an RA Vue front talks to a
Rust backend unchanged.

- **Responses**: RA's JSON envelope, `{success: true, data}` or `{success: false, errors}`.
- **Input**: the request as one PHP-style JSON object (query string merged with the body,
  `a[b]=1` and `items[]=x` nested).
- **Rows as JSON**: MySQL rows as `serde_json` maps, shaped like Eloquent hands them to RA
  presenters, plus create/update/meta helpers.
- **Auth**: JWT login, users in teams with roles, invites, password reset, and the
  `/auth/...` routes of `ra-auth.php`.
- **Mail**: a Mailgun transport and the RA mail layout.
- **Uploads and strings**: stored uploads, square-cropped images, and Laravel's `Str`
  helpers.

The library is named `ra`, so apps write `ra::success(...)`, `ra::auth::User`,
`ra::db::rows(...)`.

## Requirements

- Rust 1.99 or newer (Laravel Rust 0.2's minimum).
- MySQL. `ra::db` reads MySQL rows only.
- Laravel Rust 0.2. This crate enables its `database-mysql` and `redis` features.

## Install

```bash
cargo add ra-laravel-rust
```

Register the provider in `src/app.rs`:

```rust
use laravel::Application;

Application::configure()
    .with_providers(|providers| {
        providers.add(ra::RaServiceProvider);
    })
```

The provider:

- adds the [migrations](#migrations);
- adds `set_user` as global middleware, so every request carrying a JWT knows its user;
- renders `ra::fail(...)` errors as RA error responses;
- registers the `mailgun` mailer.

Mount the auth routes from one of your route files:

```rust
use laravel::prelude::*;

pub fn routes(route: &mut Router) {
    ra::auth::routes(route);
}
```

## Configuration

Everything is read from `.env`:

| Variable | Default | |
| --- | --- | --- |
| `JWT_SECRET` | | Signs the HS256 tokens. Required for auth. |
| `JWT_INPUT` | `jwt_token` | The query param the token comes in (a `Bearer` header works too). |
| `FRONT_URL` | | The front's URL, for mail links and the mail logo. |
| `BACK_URL` | | The backend's URL. |
| `UPLOADS_URL` | | Where uploads are served from. |
| `UPLOADS_PATH` | `public/uploads` | Where uploads are written, relative to the app unless absolute. |
| `RA_AUTH_SEND_WELCOME_MAIL` | `true` | Mail new accounts a welcome. |
| `RA_AUTH_ACTIVATION_REQUIRED` | `false` | New accounts confirm their email before logging in. |
| `RA_AUTH_TEAM_ROLES` | `admin,member` | The roles an owner may give. |
| `RA_AUTH_MAIL_SUBJECT_WELCOME` | `Welcome to {{app_name}}` | |
| `RA_AUTH_MAIL_SUBJECT_FORGOT_PASSWORD` | `Reset your password - {{app_name}}` | |
| `RA_AUTH_MAIL_SUBJECT_INVITE` | `You have been invited to join {{team_name}} - {{app_name}}` | |
| `MAILGUN_DOMAIN` | | |
| `MAILGUN_SECRET` | | |
| `MAILGUN_ENDPOINT` | `api.mailgun.net` | `api.eu.mailgun.net` for an EU domain. |

Set `MAIL_MAILER=mailgun` to send mail through Mailgun. In code, `ra::config()` returns
these settings.

## Responses

```rust
use laravel::http::{Response, StatusCode};

async fn show() -> laravel::Result<Response> {
    ra::success(json!({ "name": "Ada" }))      // 200 {success: true, data: {...}}
}

async fn save() -> laravel::Result<Response> {
    ra::ok()                                    // 200 {success: true, data: []}
}

async fn refuse() -> laravel::Result<Response> {
    ra::error("Not allowed.")                   // 400 {success: false, errors: ["Not allowed."]}
}

async fn missing() -> laravel::Result<Response> {
    ra::error_with_status(vec!["Not found."], StatusCode::NOT_FOUND)
}
```

`ra::fail(...)` returns an error instead of a response, so a handler or a helper can bail
out with `?` and the client still gets the RA error shape:

```rust
let Some(name) = input.str("name") else {
    return Err(ra::fail("Name is required"));
};
```

Errors are deduplicated and keep their order.

## Input

`ra::Input` is the whole request as one JSON object, like PHP's `Request::all()`. The auth
params the front appends to every request (`jwt_token`, `active_team_id`) are left out.
It reads the body, so take it as a handler's last argument:

```rust
async fn update(User(user): User, input: ra::Input) -> laravel::Result<Response> {
    let name = input.str("name");          // strings, or numbers as text
    let age = input.i64("age");            // numbers, or numeric text
    if input.filled("bio") { /* present and not empty, like !empty() */ }
    if input.has("note") { /* present and not null, like isset() */ }

    let image = input.image().await?;      // the `image` field of a multipart form
    let file = input.file().await?;        // the `file` field

    ra::ok()
}
```

`input.data` is the underlying `serde_json` map.

## Database

`ra::db` works with rows as `ra::db::Item` (a `serde_json::Map`). Every column keeps its
name, dates read `Y-m-d H:i:s`, decimals that are whole stay integers, and JSON columns
come back as JSON.

```rust
use laravel::db::{self, col};
use ra::db::ItemExt;

let mut posts = ra::db::rows(db::table("post").filter(col("team_id").eq(team_id))).await?;
let post = ra::db::row(db::table("post").filter(col("uuid").eq(uuid))).await?;
let post = ra::db::find("post", 7).await?;

ra::db::cast_bool_many(&mut posts, &["is_published"]);  // Eloquent's boolean casts
ra::db::hide_many(&mut posts, &["secret"]);             // Eloquent's $hidden
ra::db::load_meta_for_many(&mut posts, "post_meta", "post_id", &[]).await?;

let ids = ra::db::pluck_ids(&posts);
let by_id = ra::db::key_by(posts, "id");
```

Writing takes an `Item` too. `create` and `update` set `created_at` / `updated_at`:

```rust
let id = ra::db::create("post", &item).await?;
let post = ra::db::create_row("post", &item).await?;   // insert and read back
ra::db::update(db::table("post").filter(col("id").eq(id)), &item).await?;
ra::db::save_meta("post_meta", "post_id", id, "color", &json!("red")).await?;
```

`ItemExt` adds `id()`, `i64()`, `str()`, `has()`, `filled()` and `truthy()` to any row or
input map. `ra::db::now()`, `now_plus(seconds)` and `from_unix(seconds)` give timestamps
as MySQL stores them.

## Auth

Users belong to teams with a role (`owner`, plus the roles in `RA_AUTH_TEAM_ROLES`). The
front sends the JWT with every request. `set_user` loads the user and their active team.
The active team defaults to the token's team, and a request may act as another team the
user belongs to with `active_team_id` (query) or `X-Team-Id` (header).

Handlers ask for the user with an extractor:

```rust
use ra::auth::{OptionalUser, User};

async fn dashboard(User(user): User) -> laravel::Result<Response> {
    // a guest gets {success: false, errors: ["Not logged."]}
    ra::success(json!({ "team": user.team_id(), "role": user.role() }))
}

async fn landing(OptionalUser(user): OptionalUser) -> laravel::Result<Response> {
    ra::success(user.is_some())
}
```

`AuthUser` has `id()`, `uuid()`, `email()`, `team()`, `team_id()`, `role()`,
`has_role(&[...])`, `token()` for a fresh JWT, and `log(kind, message, device)` for
`user_log`. Its `item` is the presented user: columns without password and timestamps,
`meta`, and `team` with the user's `role` and the team's `meta`.

Guard your own routes with the same middleware the auth routes use:

```rust
use ra::auth::{logged, not_logged, team_role};

route.middleware(logged).group(|route| { /* logged users */ });
route.middleware((logged, team_role("owner|admin"))).group(|route| { /* owners and admins */ });
```

### Routes

`ra::auth::routes` adds:

| | Routes |
| --- | --- |
| Guests | `POST /auth/user/register`, `login`, `forgot-password`, `reset-password`, `confirm` |
| Anyone | `POST /auth/user/accept-invite` |
| Logged | `GET /auth/user/get`, `POST /auth/user/patch`, `upload-profile-image`; `GET /auth/team`; `POST /auth/team/create`, `single/{team_id}`, `switch/{team_id}`, `leave/{team_id}` |
| Team owner | `GET /auth/team/edit/{team_id}`, `delete/{team_id}`, `list-members/{team_id}`, `delete-invite/{team_id}/{id}`; `POST /auth/team/update/{team_id}`, `patch/{team_id}`, `upload-image/{team_id}`, `change-role/{team_id}`, `invite/{team_id}`, `resend-invite/{team_id}/{invite_id}` |
| Owner or admin | `GET /auth/team/delete-member/{team_id}/{id}` |

### Hooks

An app changes what the auth domains do once, in `src/app.rs`:

```rust
use ra::auth::{HookFuture, Hooks};

fn team_joined(team_id: i64, user_id: i64) -> HookFuture {
    Box::pin(async move {
        // a user accepted an invite
        Ok(())
    })
}

ra::auth::set_hooks(Hooks {
    new_user_meta: vec![("dark_mode".into(), "1".into())],
    team_joined: Some(team_joined),
    ..Default::default()
});
```

| Hook | |
| --- | --- |
| `new_user_meta` | Meta every new account starts with. |
| `user_meta_fields` | The user meta `/auth/user/patch` may change. Default: `first_name`, `last_name`, `profile_image_path`, `dark_mode`, `lang`. |
| `transform_user_meta` | Runs on patched user meta before it's saved. |
| `team_joined` | A user joined a team: `(team_id, user_id)`. |
| `member_removed` | A user left a team or was removed: `(team_id, user_id)`. |
| `team_meta_saved` | A team meta value was created or changed: `(team_id, key)`. |

`ra::auth::jwt::generate` / `validate` sign and check tokens. The format is HS256 and
compatible with `firebase/php-jwt`.

## Mail

```rust
ra::mail::send("ada@example.com", "Your report", &format!(
    r#"<div class="title">Hi {}</div><div class="normal-text">It's ready.</div>"#,
    ra::mail::escape(&name),
))?;
```

`send` wraps the body in the RA mail layout: the logo from `{FRONT_URL}/images/logo.png`,
a centered body, and the app name. Mail goes out in the background, so a request never
waits on the provider. The layout styles `.title`, `.normal-text`, `.text-center`, `.btn`
and `.btn--primary`.

## Uploads

```rust
let image = input.image().await?;
ra::upload::validate_image(image.as_ref())?;   // required, an image, at most 5 MB
let path = ra::upload::store_image(image.as_ref().unwrap(), "/teams/3", 10, 300).await?;
// "/teams/3/my-photo-a8Kd02LmQz.jpg", cropped to fill 300x300 (svgs are kept as they are)

let path = ra::upload::store(&file, "/documents", 10).await?;
```

Files are stored under `UPLOADS_PATH` as `{slug of the original name}-{random}.{ext}`. The
returned path is relative to the uploads folder.

## Strings

`ra::str::random(length)`, `random_lower(length)`, `uuid()`, `slug(value)` (accents folded,
so `café` becomes `cafe`) and `limit(value, length)`.

## Migrations

The provider adds these tables, created by your app's `migrate` command:

- `log`, `revision`
- `user`, `user_meta`, `user_log`, `user_code`
- `team`, `team_meta`, `team_member`, `team_invite`

## License

ISC
