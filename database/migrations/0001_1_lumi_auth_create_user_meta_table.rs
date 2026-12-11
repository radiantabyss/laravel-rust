use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("user_meta", |table| {
            table.big_increments("id");
            table.integer("user_id").index();
            table.string("key").index();
            table.string("value").length(500).nullable();
        })
        .await
}
