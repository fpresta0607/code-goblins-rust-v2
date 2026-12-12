use crate::{
    decision_model::{Gh, GhReader},
    projects::{MAX_TEXT, ProjectService, git_read, validate_relative},
    shows::{is_hidden, visible},
    state::StateStore,
    tasks::shipped_quests,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};
use tokio::sync::Mutex;

pub const GITHUB_READS: [[&str; 2]; 2] = [["api", "graphql"], ["pr", "diff"]];
pub const FETCH_FLOOR_MS: i64 = 60_000;
pub const LIST_FRESH_MS: i64 = 5 * 60_000;
const SEARCH_PAGE: usize = 50;
const MAX_SEARCH_QUERY_CHARS: usize = 256;
const MAX_DETAILS: usize = 32;
const MAX_REMOTE_BYTES: usize = 4096;
const MAX_TITLE_CHARS: usize = 512;
const MAX_BODY_CHARS: usize = 64 * 1024;
const MAX_COMMENT_CHARS: usize = 16 * 1024;
const MAX_LABELS: usize = 10;
const MAX_CHECKS: usize = 50;
const MAX_COMMENTS: usize = 30;
const GOBLINS_BRANCH: &str = "goblins/";

const ROW_FRAGMENTS: &str = "fragment PullRequestRow on PullRequest { number title state isDraft url updatedAt additions deletions headRefName author { login } repository { nameWithOwner } commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } }
fragment IssueRow on Issue { number title state url updatedAt author { login } repository { nameWithOwner } labels(first: 10) { nodes { name } } comments { totalCount } }";

const FILE_QUERY: &str = "query ReviewFile($owner: String!, $name: String!, $number: Int!, $path: String!) { repository(owner: $owner, name: $name) { pullRequest(number: $number) { commits(last: 1) { nodes { commit { oid file(path: $path) { object { ... on Blob { isTruncated isBinary text } } } } } } } } }";

const DETAIL_QUERY: &str = "query PullRequestPage($owner: String!, $name: String!, $number: Int!) { viewer { login } repository(owner: $owner, name: $name) { pullRequest(number: $number) { number title body state isDraft url updatedAt additions deletions headRefName headRefOid author { login } repository { nameWithOwner } commits(last: 1) { nodes { commit { deployments(last: 10) { nodes { latestStatus { environmentUrl } } } statusCheckRollup { state contexts(first: 50) { nodes { __typename ... on CheckRun { name status conclusion detailsUrl } ... on StatusContext { context state targetUrl } } } } } } } comments(last: 30) { nodes { author { login } body createdAt url } } } } }";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Open,
    Merged,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Checks {
    Passed,
    Failed,
    Pending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Whose {
    Mine,
    Goblins,
    Others,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PullRequestRow {
    pub project_id: String,
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub state: ItemState,
    pub is_draft: bool,
    pub url: String,
    pub author: Option<String>,
    pub head_branch: String,
    pub updated_at: String,
    pub additions: u64,
    pub deletions: u64,
    pub checks: Option<Checks>,
    pub whose: Whose,
    pub quest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IssueRow {
    pub project_id: String,
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub state: ItemState,
    pub url: String,
    pub author: Option<String>,
    pub updated_at: String,
    pub labels: Vec<String>,
    pub comments: u64,
    pub whose: Whose,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Listing {
    pub pull_requests: Vec<PullRequestRow>,
    pub issues: Vec<IssueRow>,
    pub fetched_at_ms: Option<i64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CheckLine {
    pub name: String,
    pub result: Checks,
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Comment {
    pub author: Option<String>,
    pub body: String,
    pub created_at: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PullRequestPage {
    pub row: PullRequestRow,
    pub body: String,
    pub head: String,
    pub checks: Vec<CheckLine>,
    pub deploy_url: Option<String>,
    pub comments: Vec<Comment>,
    pub diff: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PageRead {
    pub page: Option<PullRequestPage>,
    pub fetched_at_ms: Option<i64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Repository {
    project_id: String,
    cwd: PathBuf,
    name_with_owner: String,
}

#[derive(Default)]
struct Cached<T> {
    value: T,
    attempted_at_ms: Option<i64>,
}

#[derive(Default)]
struct Reads {
    listing: Cached<Listing>,
    pages: HashMap<(String, u64), Cached<PageRead>>,
}

pub struct GitHubReads {
    store: StateStore,
    projects: Arc<ProjectService>,
    reader: RwLock<Arc<dyn GhReader>>,
    reads: Mutex<Reads>,
}

impl GitHubReads {
    pub fn new(store: StateStore, projects: Arc<ProjectService>) -> Self {
        Self {
            store,
            projects,
            reader: RwLock::new(Arc::new(Gh)),
            reads: Mutex::new(Reads::default()),
        }
    }

    pub fn read_through(&self, reader: Arc<dyn GhReader>) {
        *self
            .reader
            .write()
            .expect("the gh reader lock is never poisoned") = reader;
    }

    pub async fn listing(&self) -> Listing {
        self.read_listing(LIST_FRESH_MS).await
    }

    pub async fn refresh(&self) -> Listing {
        self.read_listing(FETCH_FLOOR_MS).await
    }

    async fn read_listing(&self, older_than_ms: i64) -> Listing {
        let mut reads = self.reads.lock().await;
        let now = self.store.now_ms();
        let is_due = reads
            .listing
            .attempted_at_ms
            .is_none_or(|at| now - at >= older_than_ms.max(FETCH_FLOOR_MS));
        if is_due {
            reads.listing.attempted_at_ms = Some(now);
            match self.fetch_listing().await {
                Ok(mut listing) => {
                    listing.fetched_at_ms = Some(now);
                    reads.listing.value = listing;
                }
                Err(error) => reads.listing.value.error = Some(plain_failure(&error)),
            }
        }
        reads.listing.value.clone()
    }

    pub async fn pull_request(&self, project_id: &str, number: u64) -> Result<PageRead> {
        ensure!(number >= 1, "a pull request number counts from 1");
        let project = self.projects.get(project_id).await?;
        let key = (project.id.clone(), number);
        let mut reads = self.reads.lock().await;
        let now = self.store.now_ms();
        let cached = reads.pages.entry(key.clone()).or_default();
        if cached
            .attempted_at_ms
            .is_none_or(|at| now - at >= FETCH_FLOOR_MS)
        {
            cached.attempted_at_ms = Some(now);
            match self.fetch_page(&project.id, &project.cwd, number).await {
                Ok(page) => {
                    cached.value = PageRead {
                        page: Some(page),
                        fetched_at_ms: Some(now),
                        error: None,
                    }
                }
                Err(error) => cached.value.error = Some(plain_failure(&error)),
            }
        }
        let read = cached.value.clone();
        if reads.pages.len() > MAX_DETAILS {
            let oldest = reads
                .pages
                .iter()
                .filter(|(other, _)| **other != key)
                .min_by_key(|(_, cached)| cached.attempted_at_ms)
                .map(|(other, _)| other.clone());
            if let Some(oldest) = oldest {
                reads.pages.remove(&oldest);
            }
        }
        Ok(read)
    }

    pub async fn pull_request_file(
        &self,
        project_id: &str,
        number: u64,
        head: &str,
        path: &str,
    ) -> Result<String> {
        ensure!(number >= 1, "a pull request number counts from 1");
        validate_relative(path, false)?;
        let project = self.projects.get(project_id).await?;
        let repository = self
            .repository_of(&project.cwd)
            .await
            .context("this project's remote is not on GitHub")?;
        let (owner, name) = repository
            .split_once('/')
            .context("a GitHub repository is named owner/name")?;
        let bytes = self
            .gh(
                &project.cwd,
                vec![
                    "api".into(),
                    "graphql".into(),
                    "-f".into(),
                    format!("query={FILE_QUERY}"),
                    "-f".into(),
                    format!("owner={owner}"),
                    "-f".into(),
                    format!("name={name}"),
                    "-F".into(),
                    format!("number={number}"),
                    "-f".into(),
                    format!("path={path}"),
                ],
            )
            .await?;
        let reply: serde_json::Value = serde_json::from_slice(&bytes)?;
        let commit = &reply["data"]["repository"]["pullRequest"]["commits"]["nodes"][0]["commit"];
        ensure!(
            commit["oid"] == head,
            "the pull request changed since it was opened"
        );
        let blob = &commit["file"]["object"];
        ensure!(
            blob["isTruncated"] == false && blob["isBinary"] == false,
            "whole file unavailable"
        );
        let text = blob["text"].as_str().context("whole file unavailable")?;
        ensure!(
            text.len() <= MAX_TEXT,
            "file exceeds the preview size limit"
        );
        Ok(text.to_owned())
    }

    fn reader(&self) -> Arc<dyn GhReader> {
        self.reader
            .read()
            .expect("the gh reader lock is never poisoned")
            .clone()
    }

    async fn gh(&self, cwd: &Path, args: Vec<String>) -> Result<Vec<u8>> {
        ensure!(
            GITHUB_READS
                .iter()
                .any(|read| args.len() >= 2 && read[0] == args[0] && read[1] == args[1]),
            "the Git tile only reads through gh"
        );
        self.reader().read(cwd, args).await
    }

    async fn repositories(&self) -> Result<Vec<Repository>> {
        let mut found = Vec::new();
        for project in self.projects.list().await? {
            if let Some(name_with_owner) = self.repository_of(&project.cwd).await {
                found.push(Repository {
                    project_id: project.id,
                    cwd: project.cwd,
                    name_with_owner,
                });
            }
        }
        Ok(found)
    }

    async fn repository_of(&self, cwd: &Path) -> Option<String> {
        let repo = self.projects.repo(cwd).await.ok()?;
        let output = git_read(&repo, &["remote", "get-url", "origin"], MAX_REMOTE_BYTES)
            .await
            .ok()?;
        github_repository(String::from_utf8(output.checked().ok()?).ok()?.trim())
    }

    async fn shipped(&self) -> Result<HashMap<String, String>> {
        Ok(self.store.call(|db, _| shipped_quests(db)).await?)
    }

    async fn fetch_listing(&self) -> Result<Listing> {
        let repositories = self.repositories().await?;
        if repositories.is_empty() {
            return Ok(Listing::default());
        }
        let names: Vec<&str> = repositories
            .iter()
            .map(|repository| repository.name_with_owner.as_str())
            .collect();
        let chunks = search_chunks(&names);
        let mut args = vec!["api".to_owned(), "graphql".to_owned()];
        args.push("-f".into());
        args.push(format!("query={}", listing_query(chunks.len())));
        for (index, chunk) in chunks.iter().enumerate() {
            args.push("-f".into());
            args.push(format!("pr{index}={chunk} is:pr sort:updated-desc"));
            args.push("-f".into());
            args.push(format!("issue{index}={chunk} is:issue sort:updated-desc"));
        }
        let bytes = self.gh(&repositories[0].cwd, args).await?;
        let reply: GraphReply<BTreeMap<String, serde_json::Value>> =
            serde_json::from_slice(&bytes).context("GitHub answered with something unreadable")?;
        let mut data = reply.data.context("GitHub answered without data")?;
        let viewer: Viewer = serde_json::from_value(data.remove("viewer").context("no viewer")?)?;
        let shipped = self.shipped().await?;
        let project_of: HashMap<String, &str> = repositories
            .iter()
            .map(|repository| {
                (
                    repository.name_with_owner.to_lowercase(),
                    repository.project_id.as_str(),
                )
            })
            .collect();
        let mut listing = Listing::default();
        for (alias, value) in data {
            let found: Search = serde_json::from_value(value)?;
            let nodes = found
                .nodes
                .into_iter()
                .flatten()
                .filter(is_of_the_searched_type);
            for node in nodes {
                if alias.starts_with("pr") {
                    let node: PullRequestNode = serde_json::from_value(node)?;
                    if let Some(project_id) =
                        project_of.get(&node.repository.name_with_owner.to_lowercase())
                    {
                        listing.pull_requests.push(pull_request_row(
                            node,
                            project_id,
                            &viewer.login,
                            &shipped,
                        ));
                    }
                } else {
                    let node: IssueNode = serde_json::from_value(node)?;
                    if let Some(project_id) =
                        project_of.get(&node.repository.name_with_owner.to_lowercase())
                    {
                        listing
                            .issues
                            .push(issue_row(node, project_id, &viewer.login));
                    }
                }
            }
        }
        listing
            .pull_requests
            .sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        listing
            .issues
            .sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(listing)
    }

    async fn fetch_page(
        &self,
        project_id: &str,
        cwd: &Path,
        number: u64,
    ) -> Result<PullRequestPage> {
        let name_with_owner = self
            .repository_of(cwd)
            .await
            .context("this project's remote is not on GitHub")?;
        let (owner, name) = name_with_owner
            .split_once('/')
            .context("a GitHub repository is named owner/name")?;
        let bytes = self
            .gh(
                cwd,
                vec![
                    "api".into(),
                    "graphql".into(),
                    "-f".into(),
                    format!("query={DETAIL_QUERY}"),
                    "-f".into(),
                    format!("owner={owner}"),
                    "-f".into(),
                    format!("name={name}"),
                    "-F".into(),
                    format!("number={number}"),
                ],
            )
            .await?;
        let reply: GraphReply<PageData> =
            serde_json::from_slice(&bytes).context("GitHub answered with something unreadable")?;
        let data = reply.data.context("GitHub answered without data")?;
        let node = data
            .repository
            .and_then(|repository| repository.pull_request)
            .context("GitHub has no such pull request")?;
        let diff = self
            .gh(
                cwd,
                vec![
                    "pr".into(),
                    "diff".into(),
                    number.to_string(),
                    "--repo".into(),
                    name_with_owner.clone(),
                ],
            )
            .await;
        let deploy_url = node
            .row
            .commits
            .nodes
            .iter()
            .flatten()
            .filter_map(|commit| commit.commit.deployments.as_ref())
            .flat_map(|deployments| deployments.nodes.iter().rev().flatten())
            .filter_map(|deployment| deployment.latest_status.as_ref()?.environment_url.as_ref())
            .find(|address| {
                address.len() <= 2048
                    && address.starts_with("https://")
                    && !address.chars().any(is_hidden)
                    && url::Url::parse(address).is_ok_and(|url| {
                        url.has_host() && url.username().is_empty() && url.password().is_none()
                    })
            })
            .cloned();
        let checks = node
            .row
            .commits
            .nodes
            .iter()
            .flatten()
            .filter_map(|commit| commit.commit.status_check_rollup.as_ref())
            .filter_map(|rollup| rollup.contexts.as_ref())
            .flat_map(|contexts| contexts.nodes.iter().flatten())
            .filter_map(check_line)
            .take(MAX_CHECKS)
            .collect();
        let comments = node
            .comments
            .nodes
            .into_iter()
            .flatten()
            .take(MAX_COMMENTS)
            .map(|comment| Comment {
                author: comment.author.map(|author| shown(&author.login, "ghost")),
                body: bounded(&comment.body, MAX_COMMENT_CHARS),
                created_at: comment.created_at,
                url: comment.url,
            })
            .collect();
        let shipped = self.shipped().await?;
        Ok(PullRequestPage {
            row: pull_request_row(node.row, project_id, &data.viewer.login, &shipped),
            body: bounded(&node.body, MAX_BODY_CHARS),
            head: node.head_ref_oid,
            checks,
            deploy_url,
            comments,
            diff: diff
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        })
    }
}

fn is_of_the_searched_type(node: &serde_json::Value) -> bool {
    node.as_object().is_none_or(|fields| !fields.is_empty())
}

fn listing_query(chunks: usize) -> String {
    let variables: Vec<String> = (0..chunks)
        .flat_map(|index| {
            [
                format!("$pr{index}: String!"),
                format!("$issue{index}: String!"),
            ]
        })
        .collect();
    let searches: String = (0..chunks)
        .map(|index| {
            format!(
                " pr{index}: search(query: $pr{index}, type: ISSUE, first: {SEARCH_PAGE}) {{ nodes {{ ...PullRequestRow }} }} issue{index}: search(query: $issue{index}, type: ISSUE, first: {SEARCH_PAGE}) {{ nodes {{ ...IssueRow }} }}"
            )
        })
        .collect();
    format!(
        "query GitTile({}) {{ viewer {{ login }}{searches} }}\n{ROW_FRAGMENTS}",
        variables.join(", ")
    )
}

fn search_chunks(names: &[&str]) -> Vec<String> {
    let room = MAX_SEARCH_QUERY_CHARS - " is:issue sort:updated-desc".len();
    let mut chunks: Vec<String> = Vec::new();
    for name in names {
        let qualifier = format!("repo:{name}");
        match chunks.last_mut() {
            Some(chunk) if chunk.len() + 1 + qualifier.len() <= room => {
                chunk.push(' ');
                chunk.push_str(&qualifier);
            }
            _ => chunks.push(qualifier),
        }
    }
    chunks
}

pub fn github_repository(remote: &str) -> Option<String> {
    let path = if let Some(rest) = remote.strip_prefix("git@github.com:") {
        rest
    } else {
        let parsed = url::Url::parse(remote).ok()?;
        if !matches!(parsed.scheme(), "https" | "ssh" | "git") || parsed.host_str()? != "github.com"
        {
            return None;
        }
        return name_from_path(parsed.path().trim_start_matches('/'));
    };
    name_from_path(path)
}

fn name_from_path(path: &str) -> Option<String> {
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let is_part = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character))
    };
    (is_part(owner) && is_part(name) && name != "." && name != "..")
        .then(|| format!("{owner}/{name}"))
}

fn plain_failure(error: &anyhow::Error) -> String {
    let text = format!("{error:#}").to_lowercase();
    if text.contains("rate limit") {
        "GitHub's rate limit was reached".into()
    } else if text.contains("start local tool") {
        "The GitHub CLI is not installed".into()
    } else if text.contains("gh auth login")
        || text.contains("not logged")
        || text.contains("authentication")
    {
        "The GitHub CLI is not signed in".into()
    } else if text.contains("timed out") {
        "GitHub did not answer".into()
    } else if text.contains("no such pull request") {
        "GitHub has no such pull request".into()
    } else if text.contains("not on github") {
        "This project is not on GitHub".into()
    } else {
        "GitHub could not be read".into()
    }
}

fn bounded(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

fn shown(text: &str, fallback: &str) -> String {
    let line = bounded(visible(text).trim(), MAX_TITLE_CHARS);
    if line.is_empty() {
        fallback.to_owned()
    } else {
        line
    }
}

fn quest_of_branch(branch: &str) -> Option<String> {
    let task = branch.strip_prefix(GOBLINS_BRANCH)?;
    crate::projects::validate_id(task).ok()?;
    Some(task.to_owned())
}

fn rollup_checks(state: &str) -> Option<Checks> {
    match state {
        "SUCCESS" => Some(Checks::Passed),
        "FAILURE" | "ERROR" => Some(Checks::Failed),
        "PENDING" | "EXPECTED" => Some(Checks::Pending),
        _ => None,
    }
}

fn check_line(context: &CheckContext) -> Option<CheckLine> {
    match context {
        CheckContext::CheckRun {
            name,
            status,
            conclusion,
            details_url,
        } => Some(CheckLine {
            name: shown(name, "check"),
            result: match (status.as_str(), conclusion.as_deref()) {
                ("COMPLETED", Some("SUCCESS" | "NEUTRAL" | "SKIPPED")) => Checks::Passed,
                ("COMPLETED", _) => Checks::Failed,
                _ => Checks::Pending,
            },
            url: details_url.clone(),
        }),
        CheckContext::StatusContext {
            context,
            state,
            target_url,
        } => Some(CheckLine {
            name: shown(context, "status"),
            result: rollup_checks(state)?,
            url: target_url.clone(),
        }),
        CheckContext::Other => None,
    }
}

fn item_state(state: &str) -> ItemState {
    match state {
        "MERGED" => ItemState::Merged,
        "CLOSED" => ItemState::Closed,
        _ => ItemState::Open,
    }
}

fn pull_request_row(
    node: PullRequestNode,
    project_id: &str,
    viewer: &str,
    shipped: &HashMap<String, String>,
) -> PullRequestRow {
    let author = node.author.map(|author| shown(&author.login, "ghost"));
    let quest = shipped
        .get(&node.url)
        .cloned()
        .or_else(|| quest_of_branch(&node.head_ref_name));
    let whose = if quest.is_some() || node.head_ref_name.starts_with(GOBLINS_BRANCH) {
        Whose::Goblins
    } else if !viewer.is_empty() && author.as_deref() == Some(viewer) {
        Whose::Mine
    } else {
        Whose::Others
    };
    let checks = node
        .commits
        .nodes
        .into_iter()
        .flatten()
        .last()
        .and_then(|commit| commit.commit.status_check_rollup)
        .and_then(|rollup| rollup_checks(&rollup.state));
    PullRequestRow {
        project_id: project_id.to_owned(),
        repository: node.repository.name_with_owner,
        number: node.number,
        title: shown(&node.title, &format!("#{}", node.number)),
        state: item_state(&node.state),
        is_draft: node.is_draft,
        url: node.url,
        author,
        head_branch: shown(&node.head_ref_name, "branch"),
        updated_at: node.updated_at,
        additions: node.additions,
        deletions: node.deletions,
        checks,
        whose,
        quest,
    }
}

fn issue_row(node: IssueNode, project_id: &str, viewer: &str) -> IssueRow {
    let author = node.author.map(|author| shown(&author.login, "ghost"));
    IssueRow {
        project_id: project_id.to_owned(),
        repository: node.repository.name_with_owner,
        number: node.number,
        title: shown(&node.title, &format!("#{}", node.number)),
        state: item_state(&node.state),
        url: node.url,
        whose: if !viewer.is_empty() && author.as_deref() == Some(viewer) {
            Whose::Mine
        } else {
            Whose::Others
        },
        author,
        updated_at: node.updated_at,
        labels: node
            .labels
            .map(|labels| {
                labels
                    .nodes
                    .into_iter()
                    .flatten()
                    .map(|label| shown(&label.name, "label"))
                    .take(MAX_LABELS)
                    .collect()
            })
            .unwrap_or_default(),
        comments: node.comments.total_count,
    }
}

#[derive(Deserialize)]
struct GraphReply<T> {
    data: Option<T>,
}

#[derive(Deserialize)]
struct Viewer {
    login: String,
}

#[derive(Deserialize)]
struct Search {
    nodes: Vec<Option<serde_json::Value>>,
}

#[derive(Deserialize)]
struct Login {
    login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NameWithOwner {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct Rollup {
    state: String,
    #[serde(default)]
    contexts: Option<Contexts>,
}

#[derive(Deserialize)]
struct Contexts {
    nodes: Vec<Option<CheckContext>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum CheckContext {
    #[serde(rename_all = "camelCase")]
    CheckRun {
        name: String,
        status: String,
        conclusion: Option<String>,
        details_url: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    StatusContext {
        context: String,
        state: String,
        target_url: Option<String>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RollupHolder {
    status_check_rollup: Option<Rollup>,
    deployments: Option<Deployments>,
}

#[derive(Deserialize)]
struct Deployments {
    nodes: Vec<Option<Deployment>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Deployment {
    latest_status: Option<DeploymentStatus>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeploymentStatus {
    environment_url: Option<String>,
}

#[derive(Deserialize)]
struct CommitNode {
    commit: RollupHolder,
}

#[derive(Deserialize)]
struct Commits {
    nodes: Vec<Option<CommitNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequestNode {
    number: u64,
    title: String,
    state: String,
    is_draft: bool,
    url: String,
    updated_at: String,
    additions: u64,
    deletions: u64,
    head_ref_name: String,
    author: Option<Login>,
    repository: NameWithOwner,
    commits: Commits,
}

#[derive(Deserialize)]
struct Labels {
    nodes: Vec<Option<Label>>,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TotalCount {
    total_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IssueNode {
    number: u64,
    title: String,
    state: String,
    url: String,
    updated_at: String,
    author: Option<Login>,
    repository: NameWithOwner,
    labels: Option<Labels>,
    comments: TotalCount,
}

#[derive(Deserialize)]
struct PageData {
    viewer: Viewer,
    repository: Option<PageRepository>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageRepository {
    pull_request: Option<PageNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageNode {
    #[serde(flatten)]
    row: PullRequestNode,
    body: String,
    head_ref_oid: String,
    comments: PageComments,
}

#[derive(Deserialize)]
struct PageComments {
    nodes: Vec<Option<PageComment>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageComment {
    author: Option<Login>,
    body: String,
    created_at: String,
    url: String,
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{decision_model::GhFuture, projects::RegisterProject, state::Clock};
    use serde_json::{Value, json};
    use std::{
        collections::VecDeque,
        sync::{
            Mutex as StdMutex,
            atomic::{AtomicI64, Ordering},
        },
    };

    const START_MS: i64 = 1_800_000_000_000;

    struct TestClock(AtomicI64);

    impl Clock for TestClock {
        fn now_ms(&self) -> i64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    struct FakeGh {
        calls: StdMutex<Vec<Vec<String>>>,
        replies: StdMutex<VecDeque<std::result::Result<Value, String>>>,
    }

    impl FakeGh {
        fn answering(replies: Vec<std::result::Result<Value, String>>) -> Arc<Self> {
            Arc::new(Self {
                calls: StdMutex::new(Vec::new()),
                replies: StdMutex::new(replies.into()),
            })
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl GhReader for FakeGh {
        fn read<'a>(&'a self, _cwd: &'a Path, args: Vec<String>) -> GhFuture<'a> {
            self.calls.lock().unwrap().push(args.clone());
            let reply = self.replies.lock().unwrap().pop_front();
            Box::pin(async move {
                tokio::task::yield_now().await;
                match reply {
                    Some(Ok(Value::String(text))) => Ok(text.into_bytes()),
                    Some(Ok(value)) => Ok(value.to_string().into_bytes()),
                    Some(Err(stderr)) => anyhow::bail!("command failed: {stderr}"),
                    None => anyhow::bail!("the test gave gh no more answers"),
                }
            })
        }
    }

    struct Fixture {
        _root: tempfile::TempDir,
        clock: Arc<TestClock>,
        store: StateStore,
        reads: GitHubReads,
    }

    impl Fixture {
        async fn new(remotes: &[(&str, Option<&str>)]) -> Self {
            let root = tempfile::tempdir().unwrap();
            let clock = Arc::new(TestClock(AtomicI64::new(START_MS)));
            let store =
                StateStore::open_with_clock(root.path().join("state.sqlite3"), clock.clone())
                    .unwrap();
            let projects = ProjectService::open(store.clone(), root.path().join("state"))
                .await
                .unwrap();
            for (id, remote) in remotes {
                let cwd = root.path().join(id);
                std::fs::create_dir(&cwd).unwrap();
                repository_with_origin(&cwd, *remote);
                projects
                    .register(RegisterProject {
                        id: (*id).into(),
                        name: (*id).into(),
                        cwd,
                    })
                    .await
                    .unwrap();
            }
            let reads = GitHubReads::new(store.clone(), projects);
            Self {
                _root: root,
                clock,
                store,
                reads,
            }
        }

        fn pass(&self, milliseconds: i64) {
            self.clock.0.fetch_add(milliseconds, Ordering::SeqCst);
        }
    }

    fn repository_with_origin(cwd: &Path, remote: Option<&str>) {
        let git = cwd.join(".git");
        for folder in ["objects", "refs/heads", "refs/tags"] {
            std::fs::create_dir_all(git.join(folder)).unwrap();
        }
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let origin = remote.map_or(String::new(), |url| {
            format!("[remote \"origin\"]\n\turl = {url}\n")
        });
        std::fs::write(
            git.join("config"),
            format!("[core]\n\trepositoryformatversion = 0\n\tbare = false\n{origin}"),
        )
        .unwrap();
    }

    fn pull_request(
        repository: &str,
        number: u64,
        branch: &str,
        author: &str,
        updated_at: &str,
        rollup: Option<&str>,
    ) -> Value {
        json!({
            "number": number,
            "title": format!("Change {number}"),
            "state": "OPEN",
            "isDraft": false,
            "url": format!("https://github.com/{repository}/pull/{number}"),
            "updatedAt": updated_at,
            "additions": 12,
            "deletions": 3,
            "headRefName": branch,
            "author": { "login": author },
            "repository": { "nameWithOwner": repository },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": rollup.map(|state| json!({ "state": state })) } }] }
        })
    }

    fn issue(repository: &str, number: u64, author: &str, updated_at: &str) -> Value {
        json!({
            "number": number,
            "title": format!("Issue {number}"),
            "state": "CLOSED",
            "url": format!("https://github.com/{repository}/issues/{number}"),
            "updatedAt": updated_at,
            "author": { "login": author },
            "repository": { "nameWithOwner": repository },
            "labels": { "nodes": [{ "name": "bug" }, { "name": "ui" }] },
            "comments": { "totalCount": 4 }
        })
    }

    fn search_reply(pull_requests: Vec<Value>, issues: Vec<Value>) -> Value {
        json!({ "data": {
            "viewer": { "login": "owner" },
            "pr0": { "nodes": pull_requests },
            "issue0": { "nodes": issues }
        } })
    }

    fn atlas_reply() -> Value {
        search_reply(
            vec![
                pull_request(
                    "acme/atlas",
                    7,
                    "goblins/export",
                    "owner",
                    "2026-12-09T10:00:00Z",
                    Some("SUCCESS"),
                ),
                pull_request(
                    "acme/atlas",
                    9,
                    "owner/docs",
                    "owner",
                    "2026-12-10T10:00:00Z",
                    Some("FAILURE"),
                ),
                pull_request(
                    "acme/atlas",
                    3,
                    "fix/typo",
                    "someone",
                    "2026-12-01T10:00:00Z",
                    None,
                ),
                json!({}),
            ],
            vec![issue("acme/atlas", 5, "owner", "2026-12-08T10:00:00Z")],
        )
    }

    #[test]
    fn a_github_remote_names_its_repository_in_every_form() {
        let cases = [
            ("https://github.com/acme/atlas.git", Some("acme/atlas")),
            ("https://github.com/acme/atlas", Some("acme/atlas")),
            ("git@github.com:acme/atlas.git", Some("acme/atlas")),
            ("ssh://git@github.com/acme/atlas.git", Some("acme/atlas")),
            ("https://gitlab.com/acme/atlas.git", None),
            ("https://github.com.evil.test/acme/atlas", None),
            ("file:///srv/atlas.git", None),
            ("https://github.com/acme", None),
            ("https://github.com/acme/at las", None),
            ("", None),
        ];
        for (remote, expected) in cases {
            assert_eq!(github_repository(remote).as_deref(), expected, "{remote}");
        }
    }

    #[test]
    fn a_line_from_github_is_shown_without_hidden_characters() {
        let cases = [
            ("Fix login", "Fix login"),
            ("Fix\u{202e}nigol", "Fixnigol"),
            ("Fix\u{200b} login\n", "Fix login"),
            ("\u{200b}\u{2066}", "#7"),
            ("", "#7"),
        ];
        for (text, expected) in cases {
            assert_eq!(shown(text, "#7"), expected, "{text:?}");
        }
        assert_eq!(
            shown(&"t".repeat(MAX_TITLE_CHARS + 1), "#7")
                .chars()
                .count(),
            MAX_TITLE_CHARS
        );
    }

    #[test]
    fn many_repositories_split_into_searches_github_accepts() {
        let names: Vec<String> = (0..40)
            .map(|index| format!("acme/repository-{index}"))
            .collect();
        let named: Vec<&str> = names.iter().map(String::as_str).collect();

        let chunks = search_chunks(&named);

        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.len() + " is:issue sort:updated-desc".len() <= MAX_SEARCH_QUERY_CHARS);
        }
        assert_eq!(chunks.join(" ").split(' ').count(), names.len());
        assert!(
            listing_query(chunks.len()).contains(&format!("$issue{}: String!", chunks.len() - 1))
        );
    }

    #[tokio::test]
    async fn the_listing_reads_every_github_project_in_one_search() {
        let fixture = Fixture::new(&[
            ("atlas", Some("https://github.com/acme/atlas.git")),
            ("local", None),
            ("mirror", Some("https://gitlab.com/acme/mirror.git")),
        ])
        .await;
        let gh = FakeGh::answering(vec![Ok(atlas_reply())]);
        fixture.reads.read_through(gh.clone());

        let listing = fixture.reads.listing().await;

        let calls = gh.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0][..2], ["api", "graphql"]);
        assert!(calls[0].contains(&"pr0=repo:acme/atlas is:pr sort:updated-desc".to_owned()));
        assert!(calls[0].contains(&"issue0=repo:acme/atlas is:issue sort:updated-desc".to_owned()));
        assert!(!calls[0].iter().any(|arg| arg.contains("mirror")));
        let rows: Vec<(u64, Whose, Option<Checks>, Option<&str>)> = listing
            .pull_requests
            .iter()
            .map(|row| (row.number, row.whose, row.checks, row.quest.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                (9, Whose::Mine, Some(Checks::Failed), None),
                (7, Whose::Goblins, Some(Checks::Passed), Some("export")),
                (3, Whose::Others, None, None),
            ]
        );
        assert!(
            listing
                .pull_requests
                .iter()
                .all(|row| row.project_id == "atlas")
        );
        assert_eq!(listing.issues.len(), 1);
        assert_eq!(listing.issues[0].labels, ["bug", "ui"]);
        assert_eq!(listing.issues[0].comments, 4);
        assert_eq!(listing.issues[0].state, ItemState::Closed);
        assert_eq!(listing.issues[0].whose, Whose::Mine);
        assert_eq!(listing.fetched_at_ms, Some(START_MS));
        assert_eq!(listing.error, None);
    }

    #[tokio::test]
    async fn a_pull_request_the_engine_shipped_is_the_goblins_whatever_its_branch() {
        let fixture = Fixture::new(&[("atlas", Some("git@github.com:acme/atlas.git"))]).await;
        fixture
            .store
            .call(|db, _| {
                db.execute(
                    "INSERT INTO merge_train_v1(id,project_id,position,task_id,state,data) VALUES('land-x','atlas',1,'speed','landed',json_object('worktree_project_id','worktree-speed'))",
                    [],
                )?;
                db.execute(
                    "INSERT INTO ships_v1 VALUES('worktree-speed','land-x-ship','digest',json_object('url','https://github.com/acme/atlas/pull/3'))",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        fixture
            .reads
            .read_through(FakeGh::answering(vec![Ok(atlas_reply())]));

        let listing = fixture.reads.listing().await;

        let shipped = listing
            .pull_requests
            .iter()
            .find(|row| row.number == 3)
            .unwrap();
        assert_eq!(
            (shipped.whose, shipped.quest.as_deref()),
            (Whose::Goblins, Some("speed"))
        );
    }

    #[tokio::test]
    async fn gh_is_read_at_most_once_a_minute_with_one_read_in_flight() {
        let fixture = Fixture::new(&[("atlas", Some("https://github.com/acme/atlas"))]).await;
        let gh = FakeGh::answering(vec![
            Ok(atlas_reply()),
            Ok(atlas_reply()),
            Ok(atlas_reply()),
        ]);
        fixture.reads.read_through(gh.clone());

        let (first, second) = tokio::join!(fixture.reads.listing(), fixture.reads.refresh());
        assert_eq!(first, second);
        assert_eq!(gh.calls().len(), 1);

        fixture.pass(FETCH_FLOOR_MS - 1);
        fixture.reads.refresh().await;
        fixture.reads.listing().await;
        assert_eq!(gh.calls().len(), 1, "nothing reads again within the minute");

        fixture.pass(1);
        fixture.reads.listing().await;
        assert_eq!(gh.calls().len(), 1, "a listing is fresh for five minutes");
        let refreshed = fixture.reads.refresh().await;
        assert_eq!(
            gh.calls().len(),
            2,
            "a refresh reads once the minute has passed"
        );
        assert_eq!(refreshed.fetched_at_ms, Some(START_MS + FETCH_FLOOR_MS));

        fixture.pass(LIST_FRESH_MS);
        fixture.reads.listing().await;
        assert_eq!(gh.calls().len(), 3, "a stale listing reads again by itself");
    }

    #[tokio::test]
    async fn a_failed_read_keeps_the_rows_it_had_and_says_why_in_one_line() {
        let cases = [
            (
                "API rate limit exceeded for user",
                "GitHub's rate limit was reached",
            ),
            (
                "To get started with GitHub CLI, please run:  gh auth login",
                "The GitHub CLI is not signed in",
            ),
            ("Something went wrong", "GitHub could not be read"),
        ];
        for (stderr, line) in cases {
            let fixture = Fixture::new(&[("atlas", Some("https://github.com/acme/atlas"))]).await;
            fixture.reads.read_through(FakeGh::answering(vec![
                Ok(atlas_reply()),
                Err(stderr.into()),
            ]));
            let fresh = fixture.reads.listing().await;
            fixture.pass(FETCH_FLOOR_MS);

            let stale = fixture.reads.refresh().await;

            assert_eq!(stale.pull_requests, fresh.pull_requests, "{stderr}");
            assert_eq!(stale.fetched_at_ms, Some(START_MS), "{stderr}");
            assert_eq!(stale.error.as_deref(), Some(line), "{stderr}");
        }
    }

    #[tokio::test]
    async fn a_first_read_that_fails_shows_no_rows_and_the_reason() {
        let fixture = Fixture::new(&[("atlas", Some("https://github.com/acme/atlas"))]).await;
        fixture
            .reads
            .read_through(FakeGh::answering(vec![Ok(Value::String(
                "not json".into(),
            ))]));

        let listing = fixture.reads.listing().await;

        assert!(listing.pull_requests.is_empty());
        assert_eq!(listing.fetched_at_ms, None);
        assert_eq!(listing.error.as_deref(), Some("GitHub could not be read"));
    }

    #[tokio::test]
    async fn a_row_github_changed_the_shape_of_fails_the_read_instead_of_vanishing() {
        let fixture = Fixture::new(&[("atlas", Some("https://github.com/acme/atlas"))]).await;
        let mut changed = atlas_reply();
        changed["data"]["pr0"]["nodes"][0]
            .as_object_mut()
            .unwrap()
            .remove("headRefName");
        fixture
            .reads
            .read_through(FakeGh::answering(vec![Ok(changed)]));

        let listing = fixture.reads.listing().await;

        assert!(listing.pull_requests.is_empty());
        assert_eq!(listing.error.as_deref(), Some("GitHub could not be read"));
    }

    #[tokio::test]
    async fn without_a_github_project_gh_is_never_run() {
        let fixture = Fixture::new(&[("local", None)]).await;
        let gh = FakeGh::answering(Vec::new());
        fixture.reads.read_through(gh.clone());

        let listing = fixture.reads.listing().await;

        assert_eq!(gh.calls().len(), 0);
        assert_eq!(
            listing,
            Listing {
                fetched_at_ms: Some(START_MS),
                ..Listing::default()
            }
        );
    }

    fn page_reply() -> Value {
        let mut node = pull_request(
            "acme/atlas",
            7,
            "goblins/export",
            "owner",
            "2026-12-09T10:00:00Z",
            None,
        );
        node["body"] = json!("Streams the export.");
        node["headRefOid"] = json!("a".repeat(40));
        node["commits"] = json!({ "nodes": [{ "commit": { "statusCheckRollup": { "state": "FAILURE", "contexts": { "nodes": [
            { "__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": "https://github.com/acme/atlas/runs/1" },
            { "__typename": "CheckRun", "name": "lint", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": null },
            { "__typename": "CheckRun", "name": "build", "status": "IN_PROGRESS", "conclusion": null, "detailsUrl": null },
            { "__typename": "StatusContext", "context": "deploy", "state": "PENDING", "targetUrl": null }
        ] } } } }] });
        node["commits"]["nodes"][0]["commit"]["deployments"] = json!({"nodes":[
            {"latestStatus":{"environmentUrl":"https://preview.example.org/7"}},
            {"latestStatus":{"environmentUrl":"file:///outside"}},
            {"latestStatus":{"environmentUrl":"https://preview.example.org/\u{202e}7"}},
            {"latestStatus":null}
        ]});
        node["comments"] = json!({ "nodes": [{ "author": { "login": "someone" }, "body": "Looks right.", "createdAt": "2026-12-09T11:00:00Z", "url": "https://github.com/acme/atlas/pull/7#issuecomment-1" }] });
        json!({ "data": { "viewer": { "login": "owner" }, "repository": { "pullRequest": node } } })
    }

    #[tokio::test]
    async fn a_pull_request_page_reads_its_description_checks_comments_and_diff() {
        let fixture = Fixture::new(&[("atlas", Some("https://github.com/acme/atlas"))]).await;
        let diff = "diff --git a/src/export.rs b/src/export.rs\n";
        let gh = FakeGh::answering(vec![Ok(page_reply()), Ok(Value::String(diff.into()))]);
        fixture.reads.read_through(gh.clone());

        let read = fixture.reads.pull_request("atlas", 7).await.unwrap();
        let again = fixture.reads.pull_request("atlas", 7).await.unwrap();

        assert_eq!(read, again);
        let page = read.page.unwrap();
        assert_eq!(page.body, "Streams the export.");
        assert_eq!(page.row.quest.as_deref(), Some("export"));
        assert_eq!(page.row.checks, Some(Checks::Failed));
        assert_eq!(
            page.deploy_url.as_deref(),
            Some("https://preview.example.org/7")
        );
        let checks: Vec<(&str, Checks)> = page
            .checks
            .iter()
            .map(|check| (check.name.as_str(), check.result))
            .collect();
        assert_eq!(
            checks,
            [
                ("test", Checks::Passed),
                ("lint", Checks::Failed),
                ("build", Checks::Pending),
                ("deploy", Checks::Pending)
            ]
        );
        assert_eq!(page.comments[0].body, "Looks right.");
        assert_eq!(page.diff.as_deref(), Some(diff));
        let calls = gh.calls();
        assert_eq!(calls.len(), 2, "a page is read once a minute");
        assert!(
            calls[0].contains(&"number=7".to_owned())
                && calls[0].contains(&"owner=acme".to_owned())
        );
        assert_eq!(calls[1], ["pr", "diff", "7", "--repo", "acme/atlas"]);
    }

    #[tokio::test]
    async fn every_gh_call_is_a_read_and_a_page_needs_a_real_number() {
        let fixture = Fixture::new(&[("atlas", Some("https://github.com/acme/atlas"))]).await;
        let gh = FakeGh::answering(vec![
            Ok(atlas_reply()),
            Ok(page_reply()),
            Ok(Value::String(String::new())),
        ]);
        fixture.reads.read_through(gh.clone());

        fixture.reads.listing().await;
        fixture.reads.pull_request("atlas", 7).await.unwrap();
        let refused = fixture.reads.pull_request("atlas", 0).await.unwrap_err();
        let unknown = fixture.reads.pull_request("nowhere", 7).await;

        assert!(format!("{refused:#}").contains("counts from 1"));
        assert!(unknown.is_err());
        for call in gh.calls() {
            assert!(
                GITHUB_READS
                    .iter()
                    .any(|read| read[0] == call[0] && read[1] == call[1]),
                "{call:?}"
            );
            assert!(!call.iter().any(|arg| arg.contains("mutation")), "{call:?}");
            assert!(
                !call.iter().any(|arg| [
                    "merge", "close", "comment", "edit", "review", "-X", "--method"
                ]
                .contains(&arg.as_str())),
                "{call:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_page_that_cannot_be_read_says_so_and_keeps_what_it_had() {
        let fixture = Fixture::new(&[("atlas", Some("https://github.com/acme/atlas"))]).await;
        fixture.reads.read_through(FakeGh::answering(vec![
            Ok(page_reply()),
            Err("diff too large".into()),
            Err("HTTP 502".into()),
        ]));

        let first = fixture.reads.pull_request("atlas", 7).await.unwrap();
        fixture.pass(FETCH_FLOOR_MS);
        let second = fixture.reads.pull_request("atlas", 7).await.unwrap();

        assert_eq!(first.page.as_ref().unwrap().diff, None);
        assert_eq!(second.page, first.page);
        assert_eq!(second.fetched_at_ms, Some(START_MS));
        assert_eq!(second.error.as_deref(), Some("GitHub could not be read"));
    }
}
