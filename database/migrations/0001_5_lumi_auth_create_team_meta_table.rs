use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("team_meta", |table| {
            table.big_increments("id");
            table.integer("team_id").index();
            table.string("key").length(100);
            table.string("value").length(500).nullable();
        })
        .await
}
