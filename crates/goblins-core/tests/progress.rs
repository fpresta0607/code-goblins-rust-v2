#![cfg(unix)]

use goblins_core::{
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    controller::write_json,
    harness::{ChatCreateRequest, ChatService, HarnessKind, TurnRequest},
    integrations::IntegrationService,
    mcp::McpService,
    portfolio::{CeoBinding, Portfolio},
    progress::{self, Progress, SLOW_AFTER_MS, STALLED_AFTER_MS, WINDOW_MS},
    projects::{ProjectService, RegisterProject},
    resources::{ResourcePolicy, ResourceRequest},
    session::SessionService,
    state::now_ms,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use tempfile::TempDir;

const PEER: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
path=root/'terminals.json'
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def terms(): return json.loads(path.read_text()) if path.exists() else {}
for line in sys.stdin:
 r=json.loads(line); m=r['method']; p=r.get('params',{})
 if m=='hello': result={'generation':1,'version':'0.1.23','core':{'id':'progress-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
 elif m=='terminal.run':
  t=terms(); a='t'+str(len(t)+1); result={'address':a,'name':p['name'],'state':'live','labels':p['labels'],'argv':p['argv'],'cwd':p['cwd'],'pid':1234,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}; t[a]=result; path.write_text(json.dumps(t))
 elif m=='terminal.get': result=terms()[p['terminal']]
 elif m=='terminal.list': result={'terminals':[t for t in terms().values() if all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
 else: result={}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;

fn peer() -> PathBuf {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = DIRECTORY.get_or_init(|| {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("hc");
        fs::write(&path, PEER).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    directory.path().join("hc")
}

const MINUTE: i64 = 60 * 1000;
const PROJECT: &str = "atlas";
const CEO: &str = "ceo";
const SLACK_MS: i64 = 30 * 1000;

struct Fixture {
    root: TempDir,
    sessions: Arc<SessionService>,
    started_at_ms: i64,
}

struct Turn<'a> {
    chat: &'a str,
    id: &'a str,
    state: &'a str,
    created_ago_ms: i64,
    updated_ago_ms: i64,
    session: Option<&'a str>,
    cost: Option<(f64, &'a str, i64)>,
    tools: Option<(u64, u64)>,
    step: Option<&'a str>,
}

impl Default for Turn<'_> {
    fn default() -> Self {
        Self {
            chat: "chat",
            id: "turn",
            state: "completed",
            created_ago_ms: 5 * MINUTE,
            updated_ago_ms: 4 * MINUTE,
            session: None,
            cost: None,
            tools: None,
            step: None,
        }
    }
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let sessions = SessionService::open(
            &root.path().join("state"),
            &peer(),
            "progress-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(32 * 1024 * 1024),
                cpu_slot_budget: Some(2),
                max_concurrent_jobs: 2,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        Self {
            root,
            sessions,
            started_at_ms: now_ms(),
        }
    }

    fn sql(&self) -> Connection {
        Connection::open(self.root.path().join("state/state.sqlite3")).unwrap()
    }

    fn turn(&self, turn: Turn) {
        let sql = self.sql();
        sql.execute(
            "INSERT OR IGNORE INTO harness_chats(id,stored) VALUES(?1,'{}')",
            [turn.chat],
        )
        .unwrap();
        let mut stored = json!({"record":{
            "id":turn.id,"state":turn.state,
            "created_at_ms":self.started_at_ms - turn.created_ago_ms,
            "updated_at_ms":self.started_at_ms - turn.updated_ago_ms,
            "provider_session_id":turn.session}});
        if let Some((amount, currency, reported_ago_ms)) = turn.cost {
            stored["usage"] = json!({"turn_id":turn.id,"used":1,"size":2,
                "cost":{"amount":amount,"currency":currency},
                "reported_at_ms":self.started_at_ms - reported_ago_ms});
        }
        if let Some((calls, failures)) = turn.tools {
            stored["pulse"] = json!({"turn_id":turn.id,"tool_calls":calls,"tool_failures":failures,
                "reported_at_ms":self.started_at_ms - turn.updated_ago_ms});
        }
        if let Some(step) = turn.step {
            stored["activity"] = json!({"turn_id":turn.id,"label":step,
                "reported_at_ms":self.started_at_ms - turn.updated_ago_ms});
        }
        sql.execute(
            "INSERT INTO harness_turns(chat_id,id,ordinal,stored)
             VALUES(?1,?2,(SELECT COUNT(*) FROM harness_turns WHERE chat_id=?1),?3)",
            params![turn.chat, turn.id, stored.to_string()],
        )
        .unwrap();
    }

    fn quest(&self, chat: &str, quest: &str, project: &str) {
        self.sql()
            .execute(
                "INSERT INTO task_sessions_v1(chat_id,task_id,project_id,started_at_ms) VALUES(?1,?2,?3,1)",
                params![chat, quest, project],
            )
            .unwrap();
    }

    async fn read(&self) -> Progress {
        progress::read(&self.sessions.store, None).await.unwrap()
    }

    async fn chats(&self) -> Arc<ChatService> {
        ChatService::open(
            self.sessions.clone(),
            "/bin/true".into(),
            goblins_core::harness::Sandbox::start(
                Path::new("bwrap"),
                PathBuf::from("/nonexistent/owner-home"),
            )
            .await,
        )
        .await
        .unwrap()
    }

    fn checkout(&self) -> PathBuf {
        let checkout = self.root.path().join(PROJECT);
        if !checkout.exists() {
            fs::create_dir(&checkout).unwrap();
        }
        checkout
    }

    async fn chat(&self, chats: &ChatService, id: &str) {
        chats
            .create(ChatCreateRequest {
                id: id.into(),
                title: None,
                kind: HarnessKind::Acp,
                executable: "/bin/true".into(),
                cwd: self.checkout(),
                model: None,
                resources: ResourceRequest {
                    memory_bytes: 1024 * 1024,
                    disk_bytes: 0,
                    ..Default::default()
                },
                priority: 0,
                environment: Default::default(),
                options: Default::default(),
            })
            .await
            .unwrap();
    }

    async fn bridge_with_a_ceo(&self) -> Arc<BridgeService> {
        let state_dir = self.root.path().join("state");
        let store = self.sessions.store.clone();
        let projects = ProjectService::open(store.clone(), state_dir.clone())
            .await
            .unwrap();
        projects
            .register(RegisterProject {
                id: PROJECT.into(),
                name: PROJECT.into(),
                cwd: self.checkout(),
            })
            .await
            .unwrap();
        let catalog = IntegrationService::open(store.clone()).await.unwrap();
        let mcp = McpService::open(store.clone(), catalog, projects.clone())
            .await
            .unwrap();
        let bridge = BridgeService::open(
            store.clone(),
            projects,
            mcp,
            &state_dir,
            "http://127.0.0.1:43221".into(),
        )
        .await
        .unwrap();
        let chats = self.chats().await;
        self.chat(&chats, CEO).await;
        Portfolio::open(store)
            .await
            .unwrap()
            .bind(CeoBinding {
                project_id: PROJECT.into(),
                chat_id: CEO.into(),
            })
            .await
            .unwrap();
        bridge
    }
}

async fn tool(bridge: &BridgeService, chat: &str, arguments: Value) -> anyhow::Result<Value> {
    bridge
        .call(
            &BridgeScope {
                chat_id: chat.into(),
                project_id: PROJECT.into(),
                server_ids: Default::default(),
                browser_ids: Default::default(),
                read_only: false,
            },
            AgentToolCall {
                name: "goblins_progress".into(),
                arguments: arguments.as_object().unwrap().clone(),
            },
        )
        .await
}

fn ids(lines: &[progress::TurnLine]) -> Vec<&str> {
    lines.iter().map(|line| line.turn_id.as_str()).collect()
}

fn near(found: i64, expected: i64) -> bool {
    (expected..expected + SLACK_MS).contains(&found)
}

#[tokio::test]
async fn a_running_turn_that_reported_nothing_for_ten_minutes_is_stalled_and_a_long_one_is_slow() {
    let f = Fixture::new().await;
    f.quest("goblin", "quest-7", PROJECT);
    for turn in [
        Turn {
            chat: "goblin",
            id: "quiet",
            state: "running",
            created_ago_ms: 20 * MINUTE,
            updated_ago_ms: 15 * MINUTE,
            step: Some("Run the tests"),
            ..Default::default()
        },
        Turn {
            id: "busy",
            state: "running",
            created_ago_ms: 45 * MINUTE,
            updated_ago_ms: MINUTE,
            ..Default::default()
        },
        Turn {
            id: "fresh",
            state: "running",
            created_ago_ms: 9 * MINUTE,
            updated_ago_ms: 9 * MINUTE,
            ..Default::default()
        },
        Turn {
            id: "waiting",
            state: "queued",
            created_ago_ms: 90 * MINUTE,
            updated_ago_ms: 90 * MINUTE,
            ..Default::default()
        },
        Turn {
            id: "long",
            state: "completed",
            created_ago_ms: 180 * MINUTE,
            updated_ago_ms: 120 * MINUTE,
            ..Default::default()
        },
        Turn {
            id: "quick",
            state: "failed",
            created_ago_ms: 30 * MINUTE,
            updated_ago_ms: 29 * MINUTE,
            ..Default::default()
        },
        Turn {
            id: "last-week",
            state: "completed",
            created_ago_ms: 7 * WINDOW_MS,
            updated_ago_ms: 6 * WINDOW_MS,
            ..Default::default()
        },
    ] {
        f.turn(turn);
    }

    let read = f.read().await;

    assert_eq!(
        (read.window_ms, read.stalled_after_ms, read.slow_after_ms),
        (WINDOW_MS, STALLED_AFTER_MS, SLOW_AFTER_MS)
    );
    assert_eq!((read.turns, read.running, read.is_cut), (6, 3, false));
    assert_eq!(ids(&read.stalled), ["quiet"]);
    let quiet = &read.stalled[0];
    assert_eq!(
        (
            quiet.chat_id.as_str(),
            quiet.quest_id.as_deref(),
            quiet.project_id.as_deref(),
            quiet.state.as_str(),
            quiet.last_step.as_deref()
        ),
        (
            "goblin",
            Some("quest-7"),
            Some("atlas"),
            "running",
            Some("Run the tests")
        )
    );
    assert!(near(quiet.quiet_ms.unwrap(), 15 * MINUTE), "{quiet:?}");
    assert!(near(quiet.ran_ms, 20 * MINUTE), "{quiet:?}");
    assert_eq!(ids(&read.slow), ["long", "busy"]);
    assert_eq!(
        (read.slow[0].ran_ms, read.slow[0].quiet_ms),
        (60 * MINUTE, None)
    );
    assert!(near(read.slow[1].ran_ms, 45 * MINUTE), "{:?}", read.slow[1]);
    assert_eq!((read.stalled_not_listed, read.slow_not_listed), (0, 0));
}

#[tokio::test]
async fn the_tool_error_rate_is_what_turns_reported_and_cost_is_the_latest_figure_of_each_session()
{
    let f = Fixture::new().await;
    for turn in [
        Turn {
            chat: "one",
            id: "first",
            session: Some("session-one"),
            cost: Some((1.25, "USD", 50 * MINUTE)),
            tools: Some((10, 1)),
            ..Default::default()
        },
        Turn {
            chat: "one",
            id: "second",
            session: Some("session-one"),
            cost: Some((2.0, "USD", 10 * MINUTE)),
            tools: Some((6, 2)),
            ..Default::default()
        },
        Turn {
            chat: "two",
            id: "other-session",
            session: Some("session-two"),
            cost: Some((0.5, "USD", 20 * MINUTE)),
            ..Default::default()
        },
        Turn {
            chat: "three",
            id: "other-money",
            session: Some("session-three"),
            cost: Some((3.0, "EUR", 20 * MINUTE)),
            tools: Some((4, 0)),
            ..Default::default()
        },
        Turn {
            chat: "four",
            id: "says-no-cost",
            session: Some("session-four"),
            ..Default::default()
        },
    ] {
        f.turn(turn);
    }

    let read = serde_json::to_value(f.read().await).unwrap();

    assert_eq!(
        read["tools"],
        json!({"turns":3,"calls":20,"failed":3,"rate":0.15})
    );
    assert_eq!(
        read["cost"],
        json!([
            {"currency":"EUR","amount":3.0,"sessions":1},
            {"currency":"USD","amount":2.5,"sessions":2}
        ])
    );
    assert_eq!(read["sessions_without_cost"], 1);
}

#[tokio::test]
async fn turns_that_reported_no_tools_give_no_rate_and_no_cost_is_not_zero() {
    let f = Fixture::new().await;
    f.turn(Turn::default());

    let read = serde_json::to_value(f.read().await).unwrap();

    assert_eq!(read["tools"], json!({"turns":0,"calls":0,"failed":0}));
    assert_eq!(read["cost"], json!([]));
    assert_eq!(read["sessions_without_cost"], 1);
}

#[tokio::test]
async fn a_project_filter_keeps_that_projects_quests_and_a_bad_id_is_refused() {
    let f = Fixture::new().await;
    f.quest("alpha-goblin", "quest-a", "alpha");
    f.quest("beta-goblin", "quest-b", "beta");
    for (chat, id) in [("alpha-goblin", "a"), ("beta-goblin", "b"), ("ceo", "c")] {
        f.turn(Turn {
            chat,
            id,
            state: "running",
            created_ago_ms: 40 * MINUTE,
            updated_ago_ms: 40 * MINUTE,
            tools: Some((2, 1)),
            ..Default::default()
        });
    }

    let everything = f.read().await;
    let alpha = progress::read(&f.sessions.store, Some("alpha".into()))
        .await
        .unwrap();
    let refused = progress::read(&f.sessions.store, Some("../alpha".into())).await;

    assert_eq!(ids(&everything.stalled), ["a", "b", "c"]);
    assert_eq!(ids(&alpha.stalled), ["a"]);
    assert_eq!(ids(&alpha.slow), ["a"]);
    assert_eq!((alpha.turns, alpha.tools.calls), (1, 2));
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("invalid identifier")
    );
}

#[tokio::test]
async fn the_figures_are_the_ones_the_agents_wrapper_reported_into_the_turn_record() {
    let f = Fixture::new().await;
    let chats = f.chats().await;
    f.chat(&chats, "goblin").await;
    chats
        .turn(
            "goblin",
            TurnRequest {
                id: "turn-1".into(),
                text: "Fix the build.".into(),
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    f.sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    let stored: String = f
        .sql()
        .query_row(
            "SELECT stored FROM harness_turns WHERE chat_id='goblin' AND id='turn-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    let directory = PathBuf::from(stored["directory"].as_str().unwrap());
    let before = f.read().await;
    write_json(
        &directory.join("pulse.json"),
        &json!({"turn_id":"turn-1","tool_calls":8,"tool_failures":2,"reported_at_ms":now_ms()}),
    )
    .unwrap();
    write_json(
        &directory.join("usage.json"),
        &json!({"turn_id":"turn-1","used":10,"size":100,
            "cost":{"amount":0.75,"currency":"USD"},"reported_at_ms":now_ms()}),
    )
    .unwrap();

    chats.tick().await.unwrap();
    let after = serde_json::to_value(f.read().await).unwrap();

    assert_eq!(stored["record"]["state"], "running");
    assert_eq!((before.running, before.tools.turns), (1, 0));
    assert_eq!(
        after["tools"],
        json!({"turns":1,"calls":8,"failed":2,"rate":0.25})
    );
    assert_eq!(
        after["cost"],
        json!([{"currency":"USD","amount":0.75,"sessions":1}])
    );
    assert_eq!(after["stalled"], json!([]));
}

#[tokio::test]
async fn the_ceo_reads_progress_through_its_tool_and_a_goblin_does_not() {
    let f = Fixture::new().await;
    let bridge = f.bridge_with_a_ceo().await;
    f.quest("goblin", "quest-7", PROJECT);
    f.quest("elsewhere", "quest-9", "other");
    for (chat, id) in [("goblin", "quiet"), ("elsewhere", "far")] {
        f.turn(Turn {
            chat,
            id,
            state: "running",
            created_ago_ms: 20 * MINUTE,
            updated_ago_ms: 15 * MINUTE,
            tools: Some((4, 1)),
            ..Default::default()
        });
    }

    let everything = tool(&bridge, CEO, json!({})).await.unwrap();
    let one_project = tool(&bridge, CEO, json!({"project_id":PROJECT}))
        .await
        .unwrap();
    let bad_project = tool(&bridge, CEO, json!({"project_id":"../atlas"})).await;
    let goblin = tool(&bridge, "goblin", json!({})).await;

    assert_eq!(everything["tools"]["calls"], 8, "{everything}");
    assert_eq!(everything["stalled"].as_array().unwrap().len(), 2);
    assert_eq!(one_project["tools"]["calls"], 4, "{one_project}");
    assert_eq!(one_project["stalled"][0]["quest_id"], "quest-7");
    assert_eq!(one_project["stalled"].as_array().unwrap().len(), 1);
    assert!(
        bad_project
            .unwrap_err()
            .to_string()
            .contains("invalid identifier")
    );
    assert!(goblin.is_err());
}

async fn steps_of_a_read_behind(finished: usize) -> u64 {
    let f = Fixture::new().await;
    let old = f.started_at_ms - 3 * WINDOW_MS;
    f.sql()
        .execute_batch(&format!(
            "INSERT INTO harness_chats(id,stored) VALUES('history','{{}}');
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{finished})
             INSERT INTO harness_turns(chat_id,id,ordinal,stored)
             SELECT 'history','old-'||i,i,json_object('record',json_object('id','old-'||i,
                'state','completed','created_at_ms',{old},'updated_at_ms',{old})) FROM n;"
        ))
        .unwrap();
    f.turn(Turn {
        id: "now",
        state: "running",
        created_ago_ms: 40 * MINUTE,
        updated_ago_ms: 40 * MINUTE,
        ..Default::default()
    });

    let before = f.sessions.store.steps();
    let read = f.read().await;
    let steps = f.sessions.store.steps() - before;

    assert_eq!(ids(&read.stalled), ["now"]);
    assert_eq!(read.turns, 1);
    steps
}

#[tokio::test]
async fn a_read_does_the_same_work_behind_six_hundred_or_three_thousand_finished_turns() {
    let short = steps_of_a_read_behind(600).await;
    let long = steps_of_a_read_behind(3000).await;

    assert_eq!(long, short, "SQLite steps of one read");
}
