use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("user_code", |table| {
            table.big_increments("id");
            table.integer("user_id").index();
            table.string("type");
            table.string("code");
            table.timestamp("expires_at").nullable();
            table.timestamps();
        })
        .await
}
