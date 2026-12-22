//! The host discovers skills. The backend passes the declared sources without reading them.
#[path = "../common/mod.rs"]
mod common;
mod launch;
use common::{HerdrFixture, TempDir, write_suite};
use launch::{config, launch, launch_body, save_task, start};
use serde_json::json;
use std::{fs, path::Path};

#[tokio::test]
async fn omp_passes_exact_skill_sources_after_preview_and_empty_selection_disables_discovery() {
    let root = TempDir::new("native skill paths");
    let herdr = HerdrFixture::new("skill paths Herdr");
    let mut config = config(&root, &herdr);
    let roots_file = root.path().join("paths.toml");
    fs::write(&roots_file, "[core.roots]\nskills = 'other packages'\n").unwrap();
    config.roots = pi_argonauts::paths::Roots::load(&roots_file).unwrap();
    let initial = json!({"name":"Selected", "harness":"omp", "skills":["before"]});
    let package = write_suite(&config.suites.directory, "selected", initial);
    let collection = package.join("selected parents");
    fs::create_dir_all(collection.join("child")).unwrap();
    let skill_file = collection.join("child/SKILL.md");
    fs::write(&skill_file, [0xff, 0xfe]).unwrap();
    fs::create_dir_all(collection.join("broken/SKILL.md")).unwrap();
    let server = start(&config, &root).await;
    let task = save_task(&server, "selected", "Native skills").await;
    let body = launch_body(&server, &task).await;
    let long = format!("{}other parents #资源%", "long Windows input/".repeat(15));
    let absolute = root.path().join("uninstalled");
    write_suite(&config.suites.directory, "selected", json!({
        "name":"Selected", "harness":"omp", "skills":["selected parents", "missing/SKILL.md",
            "${core.roots.skills}/external", long, absolute]
    }));
    #[cfg(windows)]
    let _locked = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(0).open(&skill_file).unwrap()
    };
    let call = launch(&server, &herdr, body).await;
    let args = call["argv"].as_array().unwrap();
    assert_eq!(args.iter().filter(|arg| *arg == "--no-skills").count(), 1);
    let skills = args.windows(2).filter(|pair| pair[0] == "--skill")
        .map(|pair| Path::new(pair[1].as_str().unwrap())).collect::<Vec<_>>();
    assert_eq!(skills, [collection, package.join("missing/SKILL.md"),
        root.path().join("other packages/external"), package.join(long), absolute]);
    assert!(!args.iter().any(|arg| arg == "--config" || arg == "--plugin-dir"));
    assert!(!config.suites.generated_directory.exists());

    write_suite(&config.suites.directory, "selected", json!({"name":"Selected", "harness":"omp"}));
    let call = launch(&server, &herdr, launch_body(&server, &task).await).await;
    let args = call["argv"].as_array().unwrap();
    assert!(args.iter().any(|arg| arg == "--no-skills"));
    assert!(!args.iter().any(|arg| arg == "--skill" || arg == "--config"));
    assert!(!config.suites.generated_directory.exists());
}
