use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("team", |table| {
            table.big_increments("id");
            table.string("uuid");
            table.integer("created_by").index();
            table.string("name");
            table.timestamps();
        })
        .await
}
