use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("team_member", |table| {
            table.big_increments("id");
            table.integer("team_id").index();
            table.integer("user_id").index();
            table.string("role");
            table.timestamps();
        })
        .await
}
