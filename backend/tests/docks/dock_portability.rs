#[path = "../common/mod.rs"]
mod common;
use common::TempDir;
use pi_argonauts::docks::Docks;

#[tokio::test]
async fn stable_ids_can_share_a_display_name_but_not_a_directory() {
    let data = TempDir::new("dock stable identities");
    let docks = Docks::new(data.path().join("docks.json"));
    let directory = data.path().to_str().unwrap();
    let nested = data.path().join("project");
    std::fs::create_dir(&nested).unwrap();
    docks.register("person/project", directory).await.unwrap();
    assert_eq!(docks.register("other/project", directory).await.unwrap_err().code(), "directory-already-registered");
    docks.register("other/project", nested.to_str().unwrap()).await.unwrap();
    assert_eq!(docks.list().await.unwrap().len(), 2);
    assert_eq!(docks.register("person/project", directory).await.unwrap_err().code(), "already-registered");
    assert_eq!(docks.register(" ", directory).await.unwrap_err().code(), "dock-id-required");
    docks.unregister("person/project").await.unwrap();
    assert!(data.path().is_dir());
    assert_eq!(docks.list().await.unwrap()[0].id, "other/project");
    docks.rebind("other/project", directory).await.unwrap();
    assert!(common::same_path(std::path::Path::new(&docks.resolve("other/project").await.unwrap()), data.path()));
}

#[tokio::test]
async fn rebinding_changes_only_existing_id_and_never_creates_directories() {
    let data = TempDir::new("dock rebind");
    let docks = Docks::new(data.path().join("docks.json"));
    let old = data.path().join("old");
    let new = data.path().join("new");
    std::fs::create_dir(&old).unwrap();
    std::fs::create_dir(&new).unwrap();
    docks.register("plain ID without namespace restriction", old.to_str().unwrap()).await.unwrap();
    let before = docks.resolve("plain ID without namespace restriction").await.unwrap();
    docks.rebind("plain ID without namespace restriction", new.to_str().unwrap()).await.unwrap();
    assert_ne!(docks.resolve("plain ID without namespace restriction").await.unwrap(), before);
    let missing = data.path().join("not-created");
    assert!(docks.rebind("plain ID without namespace restriction", missing.to_str().unwrap()).await.is_err());
    assert!(!missing.exists());
    assert_eq!(docks.rebind("unknown", new.to_str().unwrap()).await.unwrap_err().code(), "not-registered");
}

#[tokio::test]
async fn legacy_registry_requires_explicit_migration_and_stays_untouched() {
    let data = TempDir::new("dock explicit migration required");
    let path = data.path().join("docks.json");
    let original = serde_json::json!({"docks":[{"path":data.path()}]}).to_string();
    std::fs::write(&path, &original).unwrap();
    let docks = Docks::new(path.clone());
    let error = docks.list().await.unwrap_err();
    assert_eq!(error.code(), "registry-corrupt");
    assert!(docks.register("explicit/id", data.path().to_str().unwrap()).await.is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), original);
}
