use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("log", |table| {
            table.big_increments("id");
            table.string("type");
            table.text("message");
            table.timestamps();
        })
        .await
}
