//! Stage-one server administration. Counts use the aggregate library listing
//! and a single issue-filtered item per library, never a full item download.

use reqwest::Method;
use serde::Deserialize;

use crate::{Client, Library, Result, User, lenient};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Root,
    Admin,
    User,
    Guest,
    Other,
}

impl Role {
    pub fn can_admin(self) -> bool {
        matches!(self, Self::Root | Self::Admin)
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ServerStats {
    pub books: Option<SizeStats>,
    pub podcasts: Option<SizeStats>,
    pub total: Option<SizeStats>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SizeStats {
    pub total_size: Option<u64>,
    pub num_items: Option<u64>,
    pub num_audio_files: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub version: Option<String>,
    pub scanner_disable_watcher: Option<bool>,
    /// ABS sends either a cron expression or false.
    #[serde(default, deserialize_with = "lenient::opt_text")]
    pub backup_schedule: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Authorization {
    pub user: User,
    pub server_settings: Option<Settings>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub action: Option<String>,
    pub data: Option<TaskData>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub error: Option<String>,
    pub is_failed: Option<bool>,
    pub is_finished: Option<bool>,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskData {
    pub library_id: Option<String>,
    pub library_name: Option<String>,
    pub library_item_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgress {
    pub library_item_id: String,
    /// Percent, from 0 to 100. Library scans do not emit progress.
    #[serde(default, deserialize_with = "lenient::opt_float")]
    pub progress: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OnlineUser {
    pub id: String,
    pub username: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub last_seen: Option<i64>,
    pub connections: Option<u32>,
    pub session: Option<OpenSession>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenSession {
    pub id: String,
    pub user_id: Option<String>,
    pub user: Option<SessionUser>,
    pub library_id: Option<String>,
    pub library_item_id: Option<String>,
    pub display_title: Option<String>,
    pub display_author: Option<String>,
    pub cover_path: Option<String>,
    pub device_info: Option<SessionDevice>,
    #[serde(default, deserialize_with = "lenient::opt_float")]
    pub duration: Option<f64>,
    #[serde(default, deserialize_with = "lenient::opt_float")]
    pub current_time: Option<f64>,
    pub started_at: Option<i64>,
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct SessionUser {
    pub id: String,
    pub username: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionDevice {
    pub client_name: Option<String>,
    pub device_name: Option<String>,
    pub device_description: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStats {
    pub total_items: Option<u64>,
    pub total_size: Option<u64>,
    #[serde(default, deserialize_with = "lenient::opt_float")]
    pub total_duration: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LibrarySummary {
    #[serde(flatten)]
    pub library: Library,
    pub stats: Option<LibraryStats>,
}

impl Client {
    /// Last role returned by sign-in, refresh, `me` or `authorize`.
    pub fn role(&self) -> Option<Role> {
        *self.inner.role.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn remember_user(&self, user: &User) {
        let role = user.kind.as_deref().map(|s| match s {
            "root" => Role::Root,
            "admin" => Role::Admin,
            "user" => Role::User,
            "guest" => Role::Guest,
            _ => Role::Other,
        });
        *self.inner.role.lock().unwrap_or_else(|e| e.into_inner()) = role;
    }

    /// Rechecks the account's role without replacing its credentials.
    pub async fn authorize(&self) -> Result<Authorization> {
        let bytes = self.send_json(Method::POST, self.url("api/authorize", &[]), &serde_json::json!({})).await?;
        let reply: Authorization = crate::error::decode_secret(&bytes)?;
        self.remember_user(&reply.user);
        Ok(reply)
    }

    pub async fn server_stats(&self) -> Result<ServerStats> {
        self.get(self.url("api/stats/server", &[])).await
    }

    pub async fn tasks(&self) -> Result<Vec<Task>> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default, deserialize_with = "lenient::list")]
            tasks: Vec<Task>,
        }
        Ok(self.get::<Reply>(self.url("api/tasks", &[])).await?.tasks)
    }

    pub async fn open_sessions(&self) -> Result<Vec<OpenSession>> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default, deserialize_with = "lenient::list")]
            sessions: Vec<OpenSession>,
        }
        Ok(self.get::<Reply>(self.url("api/sessions/open", &[])).await?.sessions)
    }

    pub async fn online_users(&self) -> Result<Vec<OnlineUser>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Reply {
            #[serde(default, deserialize_with = "lenient::list")]
            users_online: Vec<OnlineUser>,
        }
        Ok(self.get::<Reply>(self.url("api/users/online", &[])).await?.users_online)
    }

    /// Aggregate counts for every library in one request.
    pub async fn admin_libraries(&self) -> Result<Vec<LibrarySummary>> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default, deserialize_with = "lenient::list")]
            libraries: Vec<LibrarySummary>,
        }
        let mut url = self.url("api/libraries", &[]);
        url.query_pairs_mut().append_pair("include", "stats");
        Ok(self.get::<Reply>(url).await?.libraries)
    }

    /// The filtered total, fetching at most one minified item. `limit=0`
    /// would return every issue, and filterdata includes all tags and authors.
    pub async fn library_issue_count(&self, library: &str) -> Result<Option<u64>> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default, deserialize_with = "lenient::opt_int")]
            total: Option<u64>,
        }
        let mut url = self.url("api/libraries", &[library, "items"]);
        url.query_pairs_mut().append_pair("limit", "1").append_pair("filter", "issues");
        Ok(self.get::<Reply>(url).await?.total)
    }

    pub async fn scan_library(&self, library: &str, full: bool) -> Result<()> {
        let mut url = self.url("api/libraries", &[library, "scan"]);
        if full {
            url.query_pairs_mut().append_pair("force", "1");
        }
        self.send_json(Method::POST, url, &serde_json::json!({})).await.map(drop)
    }
}

#[cfg(test)]
mod tests;
