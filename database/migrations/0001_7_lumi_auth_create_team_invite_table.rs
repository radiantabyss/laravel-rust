use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("team_invite", |table| {
            table.big_increments("id");
            table.integer("team_id").index();
            table.string("email");
            table.string("role");
            table.string("code");
            table.timestamp("expires_at");
            table.timestamps();
        })
        .await
}
