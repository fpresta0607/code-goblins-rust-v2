use super::card_words;
use crate::{
    checking::CheckingTier,
    tasks::{TaskRecord, TaskState},
};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BudgetCard {
    pub id: String,
    pub task_id: String,
    pub project_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<CheckingTier>,
    pub repairs: u32,
    pub why: String,
    pub created_at_ms: i64,
}

fn why(tier: Option<CheckingTier>, repairs: u32) -> String {
    let checking = tier.map_or("checking".to_owned(), |tier| {
        format!("{} checking", tier.name())
    });
    format!(
        "Its {checking} allows {repairs} automatic repair{} and all of them are used, yet the last check still failed. Nothing more changes until you look at it.",
        if repairs == 1 { "" } else { "s" }
    )
}

pub fn budget_cards(tasks: &[TaskRecord]) -> Vec<BudgetCard> {
    let mut cards: Vec<BudgetCard> = tasks
        .iter()
        .filter(|task| task.state == TaskState::NeedsAttention && task.is_budget_spent)
        .map(|task| {
            let tier = task.checking.as_ref().map(|checking| checking.tier);
            BudgetCard {
                id: format!(
                    "budget-{}",
                    &hex::encode(Sha256::digest(task.id.as_bytes()))[..32]
                ),
                task_id: task.id.clone(),
                project_id: task.project_id.clone(),
                title: card_words(&task.title),
                tier,
                repairs: task.repairs_used,
                why: why(tier, task.repairs_used),
                created_at_ms: task.updated_at_ms,
            }
        })
        .collect();
    cards.sort_by(|a, b| {
        a.created_at_ms
            .cmp(&b.created_at_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    cards
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task(id: &str, state: &str, is_budget_spent: bool, updated_at_ms: i64) -> TaskRecord {
        serde_json::from_value(json!({
            "id": id, "project_id": "atlas", "title": "Fix the parser", "state": state,
            "worktree": null, "worktree_project_id": format!("task-{id}"), "steps": [],
            "repairs_used": 2, "repairs_by_signature": {}, "freshness_restarts": 0,
            "gate_id": null, "verified_fingerprint": null, "plan": null, "review": null,
            "cleanup": "retained", "last_error": null, "is_budget_spent": is_budget_spent,
            "created_at_ms": 1, "updated_at_ms": updated_at_ms,
        }))
        .unwrap()
    }

    #[test]
    fn only_a_task_stopped_for_its_spent_budget_raises_a_card() {
        let cases = [
            ("needs_attention", true, 1),
            ("needs_attention", false, 0),
            ("repairing", true, 0),
            ("cancelled", true, 0),
            ("ready", false, 0),
        ];
        for (state, is_budget_spent, cards) in cases {
            let tasks = [task("fix", state, is_budget_spent, 5)];

            assert_eq!(
                budget_cards(&tasks).len(),
                cards,
                "{state} {is_budget_spent}"
            );
        }
    }

    #[test]
    fn a_card_says_in_plain_words_which_tier_ran_out_and_how_many_repairs() {
        let mut record = task("fix", "needs_attention", true, 5);
        record.repairs_used = 1;

        let [card] = budget_cards(&[record]).try_into().unwrap();

        assert_eq!(
            card.why,
            "Its checking allows 1 automatic repair and all of them are used, yet the last check still failed. Nothing more changes until you look at it."
        );
        assert_eq!(
            why(Some(CheckingTier::Deep), 3),
            "Its deep checking allows 3 automatic repairs and all of them are used, yet the last check still failed. Nothing more changes until you look at it."
        );
        assert_eq!(
            (
                card.task_id.as_str(),
                card.project_id.as_str(),
                card.repairs
            ),
            ("fix", "atlas", 1)
        );
        assert!(card.id.len() <= 128 && card.id.starts_with("budget-"));
    }

    #[test]
    fn cards_wait_oldest_first_and_each_task_has_its_own_id() {
        let tasks = [
            task("later", "needs_attention", true, 9),
            task("first", "needs_attention", true, 3),
        ];

        let cards = budget_cards(&tasks);

        assert_eq!(
            cards
                .iter()
                .map(|card| card.task_id.as_str())
                .collect::<Vec<_>>(),
            ["first", "later"]
        );
        assert_ne!(cards[0].id, cards[1].id);
    }
}
