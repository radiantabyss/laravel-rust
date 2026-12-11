use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("user_log", |table| {
            table.big_increments("id");
            table.integer("team_id").index();
            table.integer("user_id").index();
            table.string("type").index();
            table.string("message").length(500).nullable();
            table.string("device").length(500).nullable();
            table.timestamps();
        })
        .await
}
