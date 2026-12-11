use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("user", |table| {
            table.big_increments("id");
            table.string("uuid");
            table.string("type");
            table.string("username").nullable();
            table.string("email").length(100).index().nullable();
            table.string("password").nullable();
            table.string("name").nullable();
            table.boolean("is_active").default(true);
            table.timestamps();
        })
        .await
}
