use super::*;
use crate::{AbsSource, Source};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use testkit::{Answer, JsonFake};

#[tokio::test]
async fn only_root_and_admin_accounts_get_an_admin_handle() {
    for role in ["root", "admin", "user", "guest", "future"] {
        let fake = JsonFake::start(move |_| Answer::ok(format!(r#"{{"user":{{"id":"u","type":"{role}"}}}}"#)));
        let client = abs::Client::new(fake.base(), abs::DeviceInfo::new("test", "0")).unwrap().with_tokens(abs::Tokens::new("a", "r"));
        let source = AbsSource::new(accounts::AccountId::new(), client, vec![]);
        assert!(source.admin().is_none());
        source.refresh_admin().await.unwrap();
        assert_eq!(source.admin().is_some(), matches!(role, "root" | "admin"));
        assert!(!source.capabilities().live_updates);
    }
}

#[tokio::test]
async fn a_role_revoked_on_authorization_removes_the_handle_and_reports_403() {
    let revoked = Arc::new(AtomicBool::new(false));
    let flag = revoked.clone();
    let fake =
        JsonFake::start(move |_| Answer::ok(format!(r#"{{"user":{{"id":"u","type":"{}"}}}}"#, if flag.load(Ordering::Acquire) { "user" } else { "admin" })));
    let client = abs::Client::new(fake.base(), abs::DeviceInfo::new("test", "0")).unwrap().with_tokens(abs::Tokens::new("a", "r"));
    let source = AbsSource::new(accounts::AccountId::new(), client, vec![]);
    source.refresh_admin().await.unwrap();
    let admin = source.admin().unwrap();
    revoked.store(true, Ordering::Release);
    assert_eq!(admin.overview().await.unwrap_err().status(), Some(403));
    assert!(source.admin().is_none());
}

#[tokio::test]
async fn overview_maps_counts_settings_tasks_listeners_and_library_issues() {
    let fake = JsonFake::start(|s| {
        Answer::ok(match s.path() {
            "/api/authorize" => {
                r#"{"user":{"id":"u","type":"admin"},"serverSettings":{"version":"2.37.2","scannerDisableWatcher":true,"backupSchedule":false}}"#
            }
            "/api/stats/server" => r#"{"total":{"numItems":4,"totalSize":123,"numAudioFiles":6}}"#,
            "/api/tasks" => r#"{"tasks":[{"id":"t","action":"library-scan","data":{"libraryId":"l"},"startedAt":123,"isFailed":false}] }"#,
            "/api/sessions/open" => {
                r#"{"sessions":[{"id":"s","userId":"u","user":{"id":"u","username":"Jo"},"libraryItemId":"b","displayTitle":"Book","coverPath":"/secret/path","currentTime":4.5,"deviceInfo":{"model":"macOS"}}]}"#
            }
            "/api/users/online" => r#"{"usersOnline":[{"id":"u","username":"Jo"}]}"#,
            "/api/libraries" => r#"{"libraries":[{"id":"l","name":"Books","mediaType":"book","stats":{"totalItems":4}}]}"#,
            "/api/libraries/l/items" => r#"{"total":2}"#,
            _ => panic!("unexpected route {}", s.path()),
        })
    });
    let client = abs::Client::new(fake.base(), abs::DeviceInfo::new("test", "0")).unwrap().with_tokens(abs::Tokens::new("a", "r"));
    let source = AbsSource::new(accounts::AccountId::new(), client, vec![]);
    source.refresh_admin().await.unwrap();
    let admin = source.admin().unwrap();
    let overview = admin.overview().await.unwrap();
    assert_eq!(overview.server.version.as_deref(), Some("2.37.2"));
    assert_eq!(overview.total.unwrap().items, Some(4));
    assert_eq!(overview.watcher_enabled, Some(false));
    assert_eq!(overview.automatic_backups, Some(false));
    let task = admin.tasks().await.unwrap().remove(0);
    assert_eq!(task.kind, TaskKind::LibraryScan);
    assert_eq!(task.progress, None);
    assert_eq!(task.started.unwrap().millis(), 123);
    let listeners = admin.listeners().await.unwrap();
    assert_eq!(listeners.listening[0].cover.as_deref(), Some("b"));
    assert_eq!(listeners.online[0].name.as_deref(), Some("Jo"));
    let libraries = admin.libraries_summary().await.unwrap();
    assert_eq!((libraries[0].items, libraries[0].issues), (Some(4), Some(2)));
    assert!(admin.cancel_scan(&"l".into()).await.unwrap_err().is_network());
}

struct Unsupported;
#[async_trait]
impl Admin for Unsupported {}

#[tokio::test]
async fn optional_admin_methods_default_to_not_supported() {
    let admin = Unsupported;
    assert_eq!(admin.can(), AdminCaps::default());
    assert!(matches!(admin.overview().await, Err(Error::NotSupported(_))));
    assert!(matches!(admin.tasks().await, Err(Error::NotSupported(_))));
    assert!(matches!(admin.listeners().await, Err(Error::NotSupported(_))));
    assert!(matches!(admin.libraries_summary().await, Err(Error::NotSupported(_))));
    assert!(matches!(admin.scan(&"l".into(), false).await, Err(Error::NotSupported(_))));
    assert!(matches!(admin.cancel_scan(&"l".into()).await, Err(Error::NotSupported(_))));
    assert!(matches!(admin.events().await, Err(Error::NotSupported(_))));
}
