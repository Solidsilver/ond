use crate::{Client, DeviceInfo, Tokens, admin::Role};
use testkit::{Answer, JsonFake};

fn fake(path: &'static str, body: &'static str) -> (JsonFake, Client) {
    let fake = JsonFake::start(move |s| {
        assert_eq!(s.path(), path);
        assert_eq!(s.header("authorization"), Some("Bearer access"));
        Answer::ok(body)
    });
    let client = Client::new(fake.base(), DeviceInfo::new("test", "0")).unwrap().with_tokens(Tokens::new("access", "refresh"));
    (fake, client)
}

#[tokio::test]
async fn server_stats_keep_counts_and_ignore_new_fields() {
    let (_fake, client) = fake("/api/stats/server", r#"{"books":{"totalSize":120,"numItems":2,"numAudioFiles":3},"total":{"numItems":2},"future":true}"#);
    let stats = client.server_stats().await.unwrap();
    assert_eq!(stats.books.unwrap().total_size, Some(120));
    assert_eq!(stats.podcasts, None);
}

#[tokio::test]
async fn tasks_keep_scan_identity_and_failure() {
    let (_fake, client) = fake(
        "/api/tasks",
        r#"{"tasks":[{"id":"t","action":"library-scan","data":{"libraryId":"l","libraryName":"Books"},"title":"Scanning","isFailed":true,"error":"Read failed","startedAt":17}] }"#,
    );
    let task = client.tasks().await.unwrap().remove(0);
    assert_eq!(task.data.unwrap().library_id.as_deref(), Some("l"));
    assert_eq!(task.error.as_deref(), Some("Read failed"));
    assert_eq!(task.finished_at, None);
}

#[tokio::test]
async fn open_sessions_include_the_user_book_and_device() {
    let (_fake, client) = fake(
        "/api/sessions/open",
        r#"{"sessions":[{"id":"s","userId":"u","user":{"id":"u","username":"Jo"},"libraryItemId":"b","displayTitle":"Book","currentTime":12.5,"deviceInfo":{"clientName":"Rede","model":"macOS"}}],"shareSessions":[]}"#,
    );
    let session = client.open_sessions().await.unwrap().remove(0);
    assert_eq!(session.current_time, Some(12.5));
    assert_eq!(session.user.unwrap().username.as_deref(), Some("Jo"));
}

#[tokio::test]
async fn online_users_can_have_no_play_session() {
    let (_fake, client) =
        fake("/api/users/online", r#"{"usersOnline":[{"id":"u","username":"Jo","type":"admin","session":null,"connections":2}],"openSessions":[]}"#);
    assert_eq!(client.online_users().await.unwrap()[0].connections, Some(2));
}

#[tokio::test]
async fn libraries_get_aggregate_counts_in_one_listing() {
    let (fake, client) = fake("/api/libraries", r#"{"libraries":[{"id":"l","name":"Books","stats":{"totalItems":7,"totalSize":10,"totalDuration":2.5}}]}"#);
    assert_eq!(client.admin_libraries().await.unwrap()[0].stats.as_ref().unwrap().total_items, Some(7));
    assert!(fake.seen()[0].target.contains("include=stats"));
}

#[tokio::test]
async fn issues_read_only_a_single_filtered_item_for_its_total() {
    let (fake, client) = fake("/api/libraries/l/items", r#"{"results":[{"id":"b"}],"total":12,"limit":"1","page":0}"#);
    assert_eq!(client.library_issue_count("l").await.unwrap(), Some(12));
    assert!(fake.seen()[0].target.contains("limit=1&filter=issues"));
}

#[tokio::test]
async fn scans_force_a_rescan_only_when_requested() {
    let (fake, client) = fake("/api/libraries/l/scan", "");
    client.scan_library("l", false).await.unwrap();
    client.scan_library("l", true).await.unwrap();
    let seen = fake.seen();
    assert_eq!(seen[0].method, "POST");
    assert!(!seen[0].target.contains("force"));
    assert!(seen[1].target.ends_with("?force=1"));
}

#[tokio::test]
async fn authorize_rechecks_the_role_without_replacing_tokens() {
    let (fake, client) = fake(
        "/api/authorize",
        r#"{"user":{"id":"u","type":"root"},"serverSettings":{"version":"2.37.2","scannerDisableWatcher":true,"backupSchedule":false}}"#,
    );
    assert_eq!(client.authorize().await.unwrap().server_settings.unwrap().version.as_deref(), Some("2.37.2"));
    assert_eq!(client.role(), Some(Role::Root));
    assert_eq!(fake.seen()[0].method, "POST");
    assert_eq!(client.tokens().unwrap().access(), "access");
}
