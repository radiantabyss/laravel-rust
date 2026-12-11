use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("revision", |table| {
            table.big_increments("id");
            table.integer("user_id");
            table.string("type");
            table.integer("object_id");
            table.text("object");
            table.text("child_objects").nullable();
            table.timestamps();
        })
        .await
}
