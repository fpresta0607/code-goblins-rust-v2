use std::collections::{BTreeMap, VecDeque};

pub fn closes_a_waiting_ring(
    waits: &[(String, String)],
    waiter: &str,
    continues: &str,
) -> Option<Vec<String>> {
    let mut came_from: BTreeMap<&str, &str> = BTreeMap::new();
    let mut queue = VecDeque::from([continues]);
    while let Some(quest) = queue.pop_front() {
        if quest == waiter {
            let mut back_from_waiter = vec![waiter];
            while let Some(previous) = came_from.get(back_from_waiter[back_from_waiter.len() - 1]) {
                back_from_waiter.push(previous);
            }
            let mut ring = vec![waiter.to_owned()];
            ring.extend(
                back_from_waiter
                    .into_iter()
                    .rev()
                    .take_while(|step| *step != waiter)
                    .map(str::to_owned),
            );
            return Some(ring);
        }
        for (from, to) in waits {
            if from == quest && to != continues && !came_from.contains_key(to.as_str()) {
                came_from.insert(to, quest);
                queue.push_back(to);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waits(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
            .collect()
    }

    fn reaches(waits: &[(String, String)], from: &str, to: &str, quests: &[&str]) -> bool {
        let mut seen = vec![from.to_owned()];
        for _ in quests {
            let next: Vec<String> = waits
                .iter()
                .filter(|(waiter, _)| seen.contains(waiter))
                .map(|(_, continues)| continues.clone())
                .collect();
            for quest in next {
                if !seen.contains(&quest) {
                    seen.push(quest);
                }
            }
        }
        seen.iter().any(|quest| quest == to)
    }

    #[test]
    fn three_quests_choosing_each_other_in_turn_close_a_ring() {
        let earlier = waits(&[("b", "a"), ("c", "b")]);

        let ring = closes_a_waiting_ring(&earlier, "a", "c");

        assert_eq!(ring, Some(vec!["a".into(), "c".into(), "b".into()]));
    }

    #[test]
    fn a_longer_ring_is_named_in_the_order_each_waits_on_the_next() {
        let earlier = waits(&[("b", "a"), ("c", "b"), ("d", "c"), ("e", "d")]);

        let ring = closes_a_waiting_ring(&earlier, "a", "e");

        assert_eq!(
            ring,
            Some(
                vec!["a", "e", "d", "c", "b"]
                    .into_iter()
                    .map(String::from)
                    .collect()
            )
        );
        assert_eq!(closes_a_waiting_ring(&earlier, "e", "a"), None);
    }

    #[test]
    fn every_choice_among_four_quests_closes_a_ring_exactly_when_the_one_chosen_already_waits_on_the_waiter()
     {
        let quests = ["a", "b", "c", "d"];
        let pairs: Vec<(&str, &str)> = quests
            .iter()
            .flat_map(|from| quests.iter().map(move |to| (*from, *to)))
            .filter(|(from, to)| from != to)
            .collect();
        for mask in 0..(1u32 << pairs.len()) {
            let earlier: Vec<(String, String)> = pairs
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, (from, to))| ((*from).to_owned(), (*to).to_owned()))
                .collect();
            for (waiter, continues) in &pairs {
                let expected = reaches(&earlier, continues, waiter, &quests);

                let ring = closes_a_waiting_ring(&earlier, waiter, continues);

                assert_eq!(ring.is_some(), expected, "{earlier:?} {waiter} {continues}");
                if let Some(ring) = ring {
                    assert_eq!(ring[0], *waiter);
                    assert_eq!(ring[1], *continues);
                    for step in ring.windows(2).skip(1) {
                        assert!(earlier.contains(&(step[0].clone(), step[1].clone())));
                    }
                    assert!(
                        earlier.contains(&(ring[ring.len() - 1].clone(), (*waiter).to_owned()))
                    );
                }
            }
        }
    }
}
