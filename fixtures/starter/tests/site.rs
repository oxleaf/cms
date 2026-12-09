use app::models::User;
use laravel::testing::prelude::*;
use oxleaf::action::{Dispatcher, Principal, ReadRegistry};
use oxleaf::asset::{CreateFolder, FolderList};
use oxleaf::auth::provision::{self, ProvisionUser};
use oxleaf::auth::{AdminLanguage, AssignmentInput, PanelLimit, Scope, UserStatus};
use oxleaf::storage::Storage;

#[laravel::test]
async fn editor_creates_a_folder(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    let storage = app.resolve::<dyn Storage>().await;
    let mut tx = storage.begin().await?;
    let editor = provision::user(
        &mut tx,
        ProvisionUser {
            id: None,
            name: user.name.clone(),
            email: user.email.clone(),
            admin_language: AdminLanguage::En,
            password: Some("correct-horse-battery".to_owned()),
            status: UserStatus::Active,
            assignments: vec![AssignmentInput {
                role: "editor".to_owned(),
                scope: Scope::SiteGroup("main".to_owned()),
                panels: PanelLimit::All,
            }],
            last_sign_in_at: None,
        },
    )
    .await?;
    tx.commit().await?;

    let as_editor = Principal::cli_user(editor);
    app.resolve::<Dispatcher>()
        .await
        .dispatch(
            &as_editor,
            CreateFolder {
                folder: "press".to_owned(),
            },
        )
        .await?;

    app.assert_model_exists(&user).await;
    let folders = app
        .resolve::<ReadRegistry>()
        .await
        .run(&as_editor, FolderList {})
        .await?;
    assert!(
        folders.items.iter().any(|folder| folder.path == "press"),
        "{folders:?}"
    );
    Ok(())
}
