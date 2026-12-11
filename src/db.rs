//Rows as JSON objects, the way Eloquent hands them to RA presenters: every column keeps its
//name, dates read "Y-m-d H:i:s", tinyints stay numbers until a cast turns them into booleans.
//Presenters then add, rename and remove keys on the map like they would on a PHP model.

use laravel::db::sqlx::{Column, Row as _, TypeInfo, ValueRef};
use laravel::db::{self, AnyRow, Builder, FromRow, Values};
use laravel::time::civil::{Date, DateTime};
use serde_json::{Map, Number, Value};

pub type Item = Map<String, Value>;

//one row, every column decoded by its database type
pub struct Row(pub Item);

impl FromRow for Row {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        let mut item = Map::new();
        let names: Vec<String> = row.column_names().into_iter().map(str::to_owned).collect();

        for (index, name) in names.into_iter().enumerate() {
            let value = column(row, index)?;
            item.insert(name, value);
        }

        Ok(Self(item))
    }
}

fn column(row: &AnyRow, index: usize) -> laravel::Result<Value> {
    #[allow(irrefutable_let_patterns)]
    let AnyRow::MySql(native) = row else {
        return Err(laravel::Error::msg("ra::db reads MySQL rows only"));
    };

    let raw = native.try_get_raw(index)?;
    if raw.is_null() {
        return Ok(Value::Null);
    }
    let type_name = raw.type_info().name().to_uppercase();
    let name = native.columns()[index].name().to_owned();

    if type_name == "DATETIME" || type_name == "TIMESTAMP" {
        let value: DateTime = row.try_get(index)?;
        return Ok(Value::String(value.strftime("%Y-%m-%d %H:%M:%S").to_string()));
    }
    if type_name == "DATE" {
        let value: Date = row.try_get(index)?;
        return Ok(Value::String(value.strftime("%Y-%m-%d").to_string()));
    }
    if type_name.contains("UNSIGNED") && type_name.contains("INT") {
        let value: u64 = row.try_get(index)?;
        return Ok(Value::Number(value.into()));
    }
    if type_name.contains("INT") || type_name == "BOOLEAN" || type_name == "YEAR" {
        let value = native.try_get::<i64, _>(index).or_else(|_| native.try_get::<bool, _>(index).map(i64::from));
        return match value {
            Ok(value) => Ok(Value::Number(value.into())),
            Err(error) => Err(laravel::Error::msg(format!("column `{name}`: {error}"))),
        };
    }
    if type_name == "DECIMAL" || type_name == "FLOAT" || type_name == "DOUBLE" {
        let value = decimal(row, index)?;
        if let Ok(whole) = value.parse::<i64>() {
            return Ok(Value::Number(whole.into()));
        }
        let float: f64 = value.parse().unwrap_or_default();
        return Ok(Number::from_f64(float).map_or(Value::Null, Value::Number));
    }
    if type_name == "JSON" {
        let value: Value = row.try_get(index)?;
        return Ok(value);
    }

    let value = native.try_get::<String, _>(index);
    if let Ok(value) = value {
        return Ok(Value::String(value));
    }
    let bytes: Vec<u8> = row.try_get(index)?;
    Ok(Value::String(String::from_utf8_lossy(&bytes).into_owned()))
}

//DECIMAL/FLOAT columns (sums, averages) as text, so whole numbers stay integers in the JSON
fn decimal(row: &AnyRow, index: usize) -> laravel::Result<String> {
    if let Ok(value) = row.try_get::<laravel::numeric::Decimal>(index) {
        return Ok(value.to_string());
    }
    let value: f64 = row.try_get(index)?;
    Ok(value.to_string())
}

//--- querying ----------------------------------------------------------------------------

pub async fn rows(query: Builder) -> laravel::Result<Vec<Item>> {
    let rows: Vec<Row> = query.get().await?;
    Ok(rows.into_iter().map(|row| row.0).collect())
}

pub async fn row(query: Builder) -> laravel::Result<Option<Item>> {
    let row: Option<Row> = query.first().await?;
    Ok(row.map(|row| row.0))
}

pub async fn find(table: &str, id: i64) -> laravel::Result<Option<Item>> {
    row(db::table(table).filter(db::col(format!("{table}.id")).eq(id))).await
}

//--- writing -----------------------------------------------------------------------------

//now, as MySQL stores it in a timestamp column
pub fn now() -> String {
    laravel::now().strftime("%Y-%m-%d %H:%M:%S").to_string()
}

//now plus a number of seconds, e.g. an expiry
pub fn now_plus(seconds: i64) -> String {
    let at = laravel::now().timestamp().as_second() + seconds;
    from_unix(at)
}

pub fn from_unix(seconds: i64) -> String {
    match laravel::time::Timestamp::from_second(seconds) {
        Ok(at) => at.strftime("%Y-%m-%d %H:%M:%S").to_string(),
        Err(_) => now(),
    }
}

//a JSON object as insert/update values: strings, numbers, booleans and nulls bind as their
//own types, nested arrays and objects as JSON text
pub fn values(item: &Item) -> Values {
    let mut values = Values::new();
    for (key, value) in item {
        values = set(values, key, value);
    }
    values
}

pub fn set(values: Values, key: &str, value: &Value) -> Values {
    match value {
        Value::Null => values.set(key, None::<String>),
        Value::Bool(value) => values.set(key, *value),
        Value::Number(number) => {
            if let Some(value) = number.as_i64() {
                values.set(key, value)
            }
            else if let Some(value) = number.as_u64() {
                values.set(key, value)
            }
            else {
                values.set(key, number.as_f64().unwrap_or_default())
            }
        }
        Value::String(value) => values.set(key, value.clone()),
        other => values.set(key, other.to_string()),
    }
}

//insert with created_at/updated_at set, returning the new id
pub async fn create(table: &str, item: &Item) -> laravel::Result<i64> {
    let values = values(item).set("created_at", now()).set("updated_at", now());
    db::table(table).insert_get_id(values, "id").await
}

//insert with timestamps and read the row back, like Model::create()
pub async fn create_row(table: &str, item: &Item) -> laravel::Result<Item> {
    let id = create(table, item).await?;
    find(table, id).await?.ok_or_else(|| laravel::Error::msg(format!("the new {table} row is gone")))
}

//update with updated_at set
pub async fn update(query: Builder, item: &Item) -> laravel::Result<u64> {
    let values = values(item).set("updated_at", now());
    query.update(values).await
}

//--- shaping -----------------------------------------------------------------------------

//Eloquent's boolean casts: tinyint 0/1 (or "0"/"1") become false/true
pub fn cast_bool(item: &mut Item, keys: &[&str]) {
    for key in keys {
        if let Some(value) = item.get_mut(*key) {
            *value = Value::Bool(truthy(value));
        }
    }
}

pub fn cast_bool_many(items: &mut [Item], keys: &[&str]) {
    for item in items {
        cast_bool(item, keys);
    }
}

//Eloquent's $hidden
pub fn hide(item: &mut Item, keys: &[&str]) {
    for key in keys {
        item.remove(*key);
    }
}

pub fn hide_many(items: &mut [Item], keys: &[&str]) {
    for item in items {
        hide(item, keys);
    }
}

//PHP truthiness of a value that came from a form or a tinyint
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty() && value != "0" && value != "false",
        Value::Array(items) => !items.is_empty(),
        Value::Object(_) => true,
    }
}

//the ids of a list of rows, like RA's pluck($items)
pub fn pluck_ids(items: &[Item]) -> Vec<i64> {
    pluck_i64(items, "id")
}

pub fn pluck_i64(items: &[Item], key: &str) -> Vec<i64> {
    let mut ids: Vec<i64> = items.iter().filter_map(|item| int(item.get(key))).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

//a value as an integer, whether it's stored as a number or as text
pub fn int(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number.as_i64().or_else(|| number.as_f64().map(|value| value as i64)),
        Some(Value::String(text)) => text.trim().parse().ok(),
        Some(Value::Bool(value)) => Some(i64::from(*value)),
        _ => None,
    }
}

pub fn text(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Number(number)) => Some(number.to_string()),
        Some(Value::Bool(value)) => Some(if *value { "1".to_owned() } else { "0".to_owned() }),
        _ => None,
    }
}

//convenience reads on a row or an input map
pub trait ItemExt {
    fn i64(&self, key: &str) -> Option<i64>;
    fn id(&self) -> i64;
    fn str(&self, key: &str) -> Option<String>;
    //present and not null, like PHP's isset()
    fn has(&self, key: &str) -> bool;
    //present, not null and not empty, like PHP's !empty()
    fn filled(&self, key: &str) -> bool;
    fn truthy(&self, key: &str) -> bool;
}

impl ItemExt for Item {
    fn i64(&self, key: &str) -> Option<i64> {
        int(self.get(key))
    }

    fn id(&self) -> i64 {
        self.i64("id").unwrap_or_default()
    }

    fn str(&self, key: &str) -> Option<String> {
        text(self.get(key))
    }

    fn has(&self, key: &str) -> bool {
        self.get(key).is_some_and(|value| !value.is_null())
    }

    fn filled(&self, key: &str) -> bool {
        self.get(key).is_some_and(truthy)
    }

    fn truthy(&self, key: &str) -> bool {
        self.get(key).is_some_and(truthy)
    }
}

//rows keyed by a column, like RA's keyBy()
pub fn key_by(items: Vec<Item>, key: &str) -> std::collections::HashMap<i64, Item> {
    items.into_iter().filter_map(|item| item.i64(key).map(|id| (id, item))).collect()
}

//rows grouped by a column, like a collection's groupBy()
pub fn group_by(items: Vec<Item>, key: &str) -> std::collections::HashMap<i64, Vec<Item>> {
    let mut groups: std::collections::HashMap<i64, Vec<Item>> = std::collections::HashMap::new();
    for item in items {
        if let Some(id) = item.i64(key) {
            groups.entry(id).or_default().push(item);
        }
    }
    groups
}

//the key => value meta rows of many owners at once: owner id => {key: value}
pub async fn meta_for_many(table: &str, owner_column: &str, ids: &[i64], keys: &[&str]) -> laravel::Result<std::collections::HashMap<i64, Item>> {
    let mut grouped: std::collections::HashMap<i64, Item> = std::collections::HashMap::new();
    if ids.is_empty() {
        return Ok(grouped);
    }

    let query = db::table(table)
        .select([owner_column, "key", "value"])
        .filter(db::col(owner_column).is_in(ids.to_vec()))
        .when(!keys.is_empty(), |query| query.filter(db::col("key").is_in(keys.to_vec())))
        .order_by("id");
    let metas: Vec<(i64, String, Option<String>)> = query.get().await?;

    for (owner, key, value) in metas {
        grouped
            .entry(owner)
            .or_default()
            .insert(key, value.map_or(Value::Null, Value::String));
    }

    Ok(grouped)
}

//loads the meta of many rows into each row's `meta` key, like loadMetaForMany()
pub async fn load_meta_for_many(items: &mut [Item], table: &str, owner_column: &str, keys: &[&str]) -> laravel::Result<()> {
    let ids = pluck_ids(items);
    let mut metas = meta_for_many(table, owner_column, &ids, keys).await?;
    for item in items.iter_mut() {
        let meta = metas.remove(&item.id()).unwrap_or_default();
        item.insert("meta".to_owned(), Value::Object(meta));
    }
    Ok(())
}

pub async fn load_meta(item: &mut Item, table: &str, owner_column: &str, keys: &[&str]) -> laravel::Result<()> {
    load_meta_for_many(std::slice::from_mut(item), table, owner_column, keys).await
}

//updateOrCreate on a key => value meta table
pub async fn save_meta(table: &str, owner_column: &str, owner_id: i64, key: &str, value: &Value) -> laravel::Result<bool> {
    let value = text(Some(value));
    let existing: Option<(i64, Option<String>)> = db::table(table)
        .select(["id", "value"])
        .filter(db::col(owner_column).eq(owner_id) & db::col("key").eq(key))
        .first()
        .await?;

    match existing {
        Some((id, old)) => {
            if old == value {
                return Ok(false);
            }
            db::table(table).filter(db::col("id").eq(id)).update(Values::new().set("value", value)).await?;
        }
        None => {
            db::table(table)
                .insert(Values::new().set(owner_column, owner_id).set("key", key).set("value", value))
                .await?;
        }
    }

    Ok(true)
}
