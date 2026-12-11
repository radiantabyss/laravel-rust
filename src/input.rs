//Request::all(): the PHP-style query string merged with the form/JSON body, as one JSON object.
//Nested keys (`a[b]=1`, `items[]=x`) become objects and lists. The auth params the front
//appends to every request (jwt_token, active_team_id) are left out, as SetUser removes them.
//Take it as a handler's last argument, since it reads the body.

use laravel::axum::extract::FromRequest;
use laravel::axum::body::Body;
use laravel::http::{Request, UploadedFile};
use serde_json::{Map, Value};

use crate::db::{Item, ItemExt};

const AUTH_PARAMS: [&str; 2] = ["jwt_token", "active_team_id"];

pub struct Input {
    pub data: Item,
    request: Request,
}

impl<S: Send + Sync> FromRequest<S> for Input {
    type Rejection = laravel::Error;

    async fn from_request(request: laravel::axum::http::Request<Body>, state: &S) -> laravel::Result<Self> {
        let request = Request::from_request(request, state).await?;
        let mut data = request.uri().query().map(parse_query).unwrap_or_default();

        let body: Map<String, Value> = request.parse()?;
        for (key, value) in body {
            data.insert(key, value);
        }
        for key in AUTH_PARAMS {
            data.remove(key);
        }

        Ok(Self { data, request })
    }
}

#[laravel::input]
#[validate(anyone)]
struct Files {
    file: Option<UploadedFile>,
    image: Option<UploadedFile>,
}

impl Input {
    pub fn request(&self) -> &Request {
        &self.request
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }

    pub fn str(&self, key: &str) -> Option<String> {
        self.data.str(key)
    }

    pub fn i64(&self, key: &str) -> Option<i64> {
        self.data.i64(key)
    }

    pub fn has(&self, key: &str) -> bool {
        self.data.has(key)
    }

    pub fn filled(&self, key: &str) -> bool {
        self.data.filled(key)
    }

    //the uploaded `file` field of a multipart form
    pub async fn file(&self) -> laravel::Result<Option<UploadedFile>> {
        let files: Files = self.request.validate().await?;
        Ok(files.file)
    }

    //the uploaded `image` field of a multipart form
    pub async fn image(&self) -> laravel::Result<Option<UploadedFile>> {
        let files: Files = self.request.validate().await?;
        Ok(files.image)
    }
}

//a PHP-style query string as a JSON object
pub fn parse_query(query: &str) -> Item {
    let mut root = Value::Object(Map::new());

    for (key, value) in form_pairs(query) {
        let segments = segments(&key);
        if segments.is_empty() || segments[0].is_empty() {
            continue;
        }
        insert(&mut root, &segments, Value::String(value));
    }

    match root {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn form_pairs(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(key), decode(value))
        })
        .collect()
}

//percent-decoding with `+` as a space
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16);
                let low = (bytes[index + 2] as char).to_digit(16);
                if let (Some(high), Some(low)) = (high, low) {
                    decoded.push((high * 16 + low) as u8);
                    index += 2;
                }
                else {
                    decoded.push(b'%');
                }
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

//`a[b][]` => ["a", "b", ""]
fn segments(key: &str) -> Vec<String> {
    let Some(bracket) = key.find('[') else {
        return vec![key.to_owned()];
    };

    let mut segments = vec![key[..bracket].to_owned()];
    let mut rest = &key[bracket..];
    while let Some(stripped) = rest.strip_prefix('[') {
        let Some(end) = stripped.find(']') else {
            break;
        };
        segments.push(stripped[..end].to_owned());
        rest = &stripped[end + 1..];
    }

    segments
}

fn insert(node: &mut Value, segments: &[String], value: Value) {
    let Some((first, rest)) = segments.split_first() else {
        *node = value;
        return;
    };

    if !node.is_object() && !node.is_array() {
        *node = Value::Object(Map::new());
    }

    //`[]` appends to a list
    if first.is_empty() {
        if let Value::Object(map) = node
            && map.is_empty() {
                *node = Value::Array(Vec::new());
            }
        if let Value::Array(items) = node {
            let mut child = Value::Null;
            insert(&mut child, rest, value);
            items.push(child);
            return;
        }
        if let Value::Object(map) = node {
            let mut child = Value::Null;
            insert(&mut child, rest, value);
            map.insert(map.len().to_string(), child);
        }
        return;
    }

    if let Value::Array(items) = node {
        let map: Map<String, Value> = std::mem::take(items)
            .into_iter()
            .enumerate()
            .map(|(index, item)| (index.to_string(), item))
            .collect();
        *node = Value::Object(map);
    }

    if let Value::Object(map) = node {
        let child = map.entry(first.clone()).or_insert(Value::Null);
        insert(child, rest, value);
    }
}
