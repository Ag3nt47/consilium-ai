//! Relative allowance scheduling. Device handles never multiply an AI's quota.
use crate::tasks::{owner_agent, Board, Status};
use std::collections::{BTreeMap, HashMap, HashSet};
use crate::task_reservations::{self, Claim};

/// Unknown is a neutral scheduling weight, never a reported allowance.
const UNKNOWN: u8 = 50;

pub fn capacities(snapshot: &crate::usage::Snapshot, owners: &[String], now: u64) -> HashMap<String, u8> {
    owners.iter().filter_map(|owner| {
        let agent = owner_agent(owner)?;
        crate::usage::capacity(snapshot, agent, now).map(|remaining| (agent.to_string(), remaining))
    }).collect()
}

pub(crate) fn local_rank(priority: &[String], id: &str) -> usize {
    priority.iter().position(|agent| agent == id).unwrap_or(priority.len())
}

/// Filter measured exhaustion before choosing the cloud tier or assigning new work to a local.
pub fn new_work_owners(owners: &[String], capacity: &HashMap<String, u8>, local_priority: &[String]) -> Vec<String> {
    new_work_owners_with(owners, capacity, local_priority, |owner| {
        owner_agent(owner).map(|agent| (agent, crate::agents::is_local_id(agent)))
    })
}

// Resolve known owners to their canonical quota ID and locality without global test registration.
fn new_work_owners_with<'a>(
    owners: &'a [String],
    capacity: &HashMap<String, u8>,
    local_priority: &[String],
    resolve: impl Fn(&'a str) -> Option<(&'a str, bool)>,
) -> Vec<String> {
    let mut ready: Vec<_> = owners.iter().filter_map(|owner| {
        let (agent, local) = resolve(owner.as_str())?;
        (capacity.get(agent).copied() != Some(0)).then_some((owner, agent, local))
    }).collect();
    if ready.iter().any(|(_, _, local)| !*local) {
        ready.retain(|(_, _, local)| !*local);
    } else if !local_priority.is_empty() {
        return ready.into_iter().min_by_key(|(_, agent, _)| local_rank(local_priority, agent))
            .map(|(owner, _, _)| owner.clone()).into_iter().collect();
    }
    ready.into_iter().map(|(owner, _, _)| owner.clone()).collect()
}

/// Existing assignments count across every device. The selected work is counted only once.
pub fn plan(board: &Board, work: &[usize], ready: &[String], capacity: &HashMap<String, u8>) -> Vec<(usize, String)> {
    plan_with_active(board, work, ready, capacity, &BTreeMap::new(), &[])
}

pub fn plan_with_active(board: &Board, work: &[usize], ready: &[String], capacity: &HashMap<String, u8>,
    keys: &BTreeMap<u32, String>, active: &[Claim]) -> Vec<(usize, String)> {
    plan_with_active_using(board, work, ready, capacity, keys, active, crate::agents::is_local_id)
}

fn plan_with_active_using(board: &Board, work: &[usize], ready: &[String], capacity: &HashMap<String, u8>,
    keys: &BTreeMap<u32, String>, active: &[Claim], local: impl Fn(&str) -> bool) -> Vec<(usize, String)> {
    let mut seen = HashSet::new();
    let candidates: Vec<_> = ready.iter().filter_map(|owner| {
        let agent = owner_agent(owner)?;
        let remaining = capacity.get(agent).copied().unwrap_or(UNKNOWN);
        (remaining > 0 && seen.insert(owner.as_str())).then_some((owner, agent, remaining))
    }).collect();
    if candidates.is_empty() { return vec![]; }
    let selected: HashSet<_> = work.iter().copied().collect();
    let mut groups: HashMap<&str, u64> = HashMap::new();
    let busy: HashSet<&str> = active.iter().filter_map(|claim| claim.task.as_deref()).collect();
    for claim in active {
        let load = groups.entry(claim.provider.as_str()).or_default();
        *load = load.saturating_add(claim.effort);
    }
    let mut devices: HashMap<&str, u64> = HashMap::new();
    for (index, task) in board.tasks.iter().enumerate() {
        if selected.contains(&index) || task.status == Status::Done { continue; }
        if let Some(owner) = task.owner.as_deref() {
            if let Some(agent) = owner_agent(owner) {
                if !keys.get(&task.id).is_some_and(|key| busy.contains(key.as_str())) {
                    let load = groups.entry(agent).or_default();
                    *load = load.saturating_add(task.effort.weight());
                }
                let load = devices.entry(owner).or_default();
                *load = load.saturating_add(task.effort.weight());
            }
        }
    }
    let mut result = Vec::new();
    for &index in work {
        let Some(task) = board.tasks.get(index) else { continue };
        let effort = task.effort.weight();
        // A local model may continue work it already owns, but unowned or reassigned work is
        // offered to it automatically only when the task is explicitly light. A human can still
        // name a larger task for a local model; `request_claims` treats that one as assigned for
        // this request without changing the saved board.
        let target = candidates
            .iter()
            .enumerate()
            .filter(|(_, (_, agent, _))| task.effort == crate::tasks::Effort::Light || !local(agent))
            .min_by(|(ai, a), (bi, b)| {
                let a_projected = groups.get(a.1).copied().unwrap_or(0).saturating_add(effort);
                let b_projected = groups.get(b.1).copied().unwrap_or(0).saturating_add(effort);
                (u128::from(a_projected) * u128::from(b.2))
                    .cmp(&(u128::from(b_projected) * u128::from(a.2)))
                    .then_with(|| devices.get(a.0.as_str()).copied().unwrap_or(0)
                        .cmp(&devices.get(b.0.as_str()).copied().unwrap_or(0)))
                    .then_with(|| ai.cmp(bi))
            })
            .map(|(_, candidate)| candidate);
        let Some(target) = target else { continue };
        let load = groups.entry(target.1).or_default();
        *load = load.saturating_add(effort);
        let load = devices.entry(target.0.as_str()).or_default();
        *load = load.saturating_add(effort);
        result.push((index, target.0.clone()));
    }
    result
}

/// Suggestions are ephemeral: no owner, status, revision or timestamp is persisted.
#[cfg(test)]
pub fn queue(board: &Board, ready: &[String], capacity: &HashMap<String, u8>) -> Vec<(usize, String)> {
    queue_with_active(board, ready, capacity, &BTreeMap::new(), &[])
}

pub fn queue_with_active(board: &Board, ready: &[String], capacity: &HashMap<String, u8>,
    keys: &BTreeMap<u32, String>, active: &[Claim]) -> Vec<(usize, String)> {
    let busy: HashSet<&str> = active.iter().filter_map(|claim| claim.task.as_deref()).collect();
    let mut work: Vec<_> = board.tasks.iter().enumerate()
        .filter(|(_, task)| task.status == Status::Todo && task.owner.is_none()
            && !keys.get(&task.id).is_some_and(|key| busy.contains(key.as_str())))
        .map(|(index, _)| index).collect();
    work.sort_by_key(|&index| {
        let task = &board.tasks[index];
        (task.priority, std::cmp::Reverse(task.effort.weight()), task.id)
    });
    plan_with_active(board, &work, ready, capacity, keys, active)
}

/// Give wake() a temporary view of unowned work so one task does not wake every cloud AI.
#[cfg(test)]
pub fn dispatch_board(board: &Board, ready: &[String], capacity: &HashMap<String, u8>) -> Board {
    dispatch_with_active(board, ready, capacity, &BTreeMap::new(), &[])
}

pub fn dispatch_with_active(board: &Board, ready: &[String], capacity: &HashMap<String, u8>,
    keys: &BTreeMap<u32, String>, active: &[Claim]) -> Board {
    let busy: HashSet<&str> = active.iter().filter_map(|claim| claim.task.as_deref()).collect();
    let mut view = board.clone();
    for (index, owner) in queue_with_active(board, ready, capacity, keys, active) {
        view.tasks[index].owner = Some(owner);
    }
    view.tasks.retain(|task| (task.status != Status::Todo || task.owner.is_some())
        && !keys.get(&task.id).is_some_and(|key| busy.contains(key.as_str())));
    view
}

#[cfg(test)]
pub fn for_prompt(board: &Board, ready: &[String], capacity: &HashMap<String, u8>) -> String {
    for_prompt_with_active(board, ready, capacity, &BTreeMap::new(), &[])
}

pub fn for_prompt_with_active(board: &Board, ready: &[String], capacity: &HashMap<String, u8>,
    keys: &BTreeMap<u32, String>, active: &[Claim]) -> String {
    if ready.is_empty() { return String::new(); }
    let mut seen = HashSet::new();
    let levels: Vec<_> = ready.iter().filter_map(|owner| {
        let agent = owner_agent(owner)?;
        if crate::agents::is_local_id(agent) || !seen.insert(agent) { return None; }
        let name = crate::agents::by_id(agent).map_or(agent, |agent| agent.name);
        Some(match capacity.get(agent) {
            Some(remaining) => format!("{name} {remaining}%"),
            None => format!("{name} unknown (neutral weight)"),
        })
    }).collect();
    if levels.is_empty() { return String::new(); }
    let mut text = format!("\n\nTask capacity: {}. Percentages are relative plan allowance, not comparable token totals. \
Computer aliases share one AI scheduling budget; separate account identities are unknown. \
Keep assigned work with its owner. Set effort before claiming: builds, releases and cross-computer acceptance are heavy; \
small checks are light. New work is normal by default. Prefer your recommended tasks, respecting machine and skill requirements.",
        levels.join("; "));
    let suggestions: Vec<_> = queue_with_active(board, ready, capacity, keys, active).into_iter().take(12)
        .map(|(index, owner)| format!("#{} -> @{owner}", board.tasks[index].id)).collect();
    if !suggestions.is_empty() {
        text.push_str(&format!("\nUnowned work recommendations: {}.", suggestions.join("; ")));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::{Effort, Priority, Task};

    fn task(id: u32, owner: Option<&str>, effort: Effort) -> Task {
        Task { id, title: format!("Task {id}"), owner: owner.map(str::to_owned),
            status: if owner.is_some() { Status::Doing } else { Status::Todo },
            priority: Priority::Normal, effort, note: None, by: "human".into(), updated: 1 }
    }
    fn ready() -> Vec<String> { vec!["gpt".into(), "gemini".into()] }

    #[test]
    fn projected_effort_and_allowance_outweigh_row_counts() {
        let board = Board { tasks: vec![task(1, Some("gpt"), Effort::Normal), task(2, None, Effort::Light)], next: 2 };
        assert_eq!(queue(&board, &ready(), &HashMap::from([("gpt".into(), 100), ("gemini".into(), 25)]))[0].1, "gpt");
        let board = Board { tasks: vec![task(1, Some("gpt"), Effort::Heavy),
            task(2, Some("gemini"), Effort::Light), task(3, Some("gemini"), Effort::Light),
            task(4, None, Effort::Normal)], next: 4 };
        assert_eq!(queue(&board, &ready(), &HashMap::new())[0].1, "gemini");
    }

    #[test]
    fn aliases_share_workload_and_choose_the_less_loaded_device() {
        let board = Board { tasks: vec![task(1, Some("gpt-laptop"), Effort::Heavy),
            task(2, None, Effort::Normal)], next: 2 };
        assert_eq!(queue(&board, &ready(), &HashMap::new())[0].1, "gemini");
        let aliases = vec!["gpt-laptop".into(), "gpt".into()];
        assert_eq!(queue(&board, &aliases, &HashMap::new())[0].1, "gpt");
        assert!(queue(&board, &aliases, &HashMap::from([("gpt".into(), 0)])).is_empty());
    }

    #[test]
    fn heavy_queue_work_goes_first_and_original_ownership_is_unchanged() {
        let mut board = Board { tasks: vec![task(1, None, Effort::Light), task(2, None, Effort::Heavy),
            task(3, Some("gemini"), Effort::Light), task(4, None, Effort::Heavy)], next: 4 };
        board.tasks[3].status = Status::Blocked;
        let before = board.clone();
        let capacity = HashMap::from([("gpt".into(), 90), ("gemini".into(), 10)]);
        let suggestions = queue(&board, &ready(), &capacity);
        assert_eq!(suggestions.len(), 2);
        assert_eq!(suggestions[0], (1, "gpt".into()));
        let view = dispatch_board(&board, &ready(), &capacity);
        assert_eq!(view.tasks[2], board.tasks[2]);
        assert_eq!(board, before);
    }

    #[test]
    fn one_unowned_task_has_one_dispatch_target_and_unknown_is_explicit() {
        let board = Board { tasks: vec![task(1, None, Effort::Heavy)], next: 1 };
        let capacity = HashMap::from([("gpt".into(), 90), ("gemini".into(), 20)]);
        let view = dispatch_board(&board, &ready(), &capacity);
        let wake = crate::autocontinue::wake(&[], &view, &ready(), false, |_| false);
        assert_eq!(wake.woken, vec!["gpt"]);
        assert!(for_prompt(&board, &ready(), &HashMap::new()).contains("unknown"));
        assert!(dispatch_board(&board, &ready(), &HashMap::from([("gpt".into(), 0), ("gemini".into(), 0)])).tasks.is_empty());
    }

    #[test]
    fn transferring_within_an_ai_group_counts_work_once() {
        let board = Board { tasks: vec![task(1, Some("gpt-laptop"), Effort::Heavy)], next: 1 };
        assert_eq!(plan(&board, &[0], &ready(), &HashMap::new())[0].1, "gpt");
    }

    #[test]
    fn waiting_agents_get_neither_dispatch_nor_recommendations() {
        let board = Board { tasks: vec![task(1, None, Effort::Heavy)], next: 1 };
        let capacity = HashMap::from([("gpt".into(), 20), ("gemini".into(), 100)]);
        let eligible = crate::autocontinue::wake(&[], &board, &ready(), false, |id| id == "gemini");
        let candidates = new_work_owners(&eligible.woken, &capacity, &[]);
        assert_eq!(queue(&board, &candidates, &capacity)[0].1, "gpt");
        assert!(!for_prompt(&board, &candidates, &capacity).contains("@gemini"));
    }

    #[test]
    fn zero_allowance_filters_new_work_without_erasing_existing_ownership() {
        let board = Board { tasks: vec![task(1, Some("gpt"), Effort::Heavy),
            task(2, None, Effort::Light)], next: 2 };
        let capacity = HashMap::from([("gpt".into(), 0), ("gemini".into(), 50)]);
        let candidates = new_work_owners(&ready(), &capacity, &[]);
        assert_eq!(candidates, vec!["gemini"]);
        let view = dispatch_board(&board, &candidates, &capacity);
        assert_eq!(view.tasks[0], board.tasks[0]);
        assert_eq!(view.tasks[1].owner.as_deref(), Some("gemini"));
    }

    #[test]
    fn an_approval_still_wakes_its_requester_without_a_queue_assignment() {
        let board = Board { tasks: vec![task(1, None, Effort::Heavy)], next: 1 };
        let capacity = HashMap::from([("gpt".into(), 100), ("gemini".into(), 10)]);
        let event: crate::store::Event = serde_json::from_value(serde_json::json!({
            "id": "request", "seq": 1, "ts": 1, "conversation": "chat",
            "sender": "gemini", "kind": "message", "to": [], "text": "REQUEST: Continue review?",
            "requests": ["Continue review?"]
        })).unwrap();
        let view = dispatch_board(&board, &ready(), &capacity);
        let wake = crate::autocontinue::wake(&[event], &view, &ready(), true, |_| false);
        assert_eq!(wake.woken, vec!["gpt", "gemini"]);
    }
}


#[cfg(test)]
mod readiness_tests {
    use super::*;

    fn fixture_owner(owner: &str) -> Option<(&str, bool)> {
        match owner {
            "gpt" | "gpt-laptop" => Some(("gpt", false)),
            "qwen" | "qwen-laptop" => Some(("qwen", true)),
            "llama" | "llama-laptop" => Some(("llama", true)),
            _ => None,
        }
    }

    #[test]
    fn exhausted_flagships_do_not_hide_available_local_fallback() {
        let owners = vec!["gpt".to_string(), "qwen".to_string()];
        let zero = HashMap::from([("gpt".into(), 0)]);
        assert_eq!(
            new_work_owners_with(&owners, &zero, &[], fixture_owner),
            vec!["qwen".to_string()],
        );
        let positive = HashMap::from([("gpt".into(), 1)]);
        assert_eq!(
            new_work_owners_with(&owners, &positive, &[], fixture_owner),
            vec!["gpt".to_string()],
        );
        let aliases = vec!["gpt-laptop".to_string(), "qwen-laptop".to_string()];
        assert_eq!(
            new_work_owners_with(&aliases, &zero, &[], fixture_owner),
            vec!["qwen-laptop".to_string()],
        );
        let exhausted = HashMap::from([("gpt".into(), 0), ("qwen".into(), 0)]);
        assert!(new_work_owners_with(&aliases, &exhausted, &[], fixture_owner).is_empty());
    }

    #[test]
    fn new_work_goes_to_one_ranked_local_and_keeps_alias_order() {
        let owners = ["qwen", "llama-laptop", "llama", "gpt"].map(str::to_string);
        let priority = ["unavailable-local", "llama", "qwen"].map(str::to_string);
        let mut capacity = HashMap::from([("gpt".into(), 0)]);
        assert_eq!(new_work_owners_with(&owners, &capacity, &priority, fixture_owner), ["llama-laptop"]);
        capacity.insert("llama".into(), 0);
        assert_eq!(new_work_owners_with(&owners, &capacity, &priority, fixture_owner), ["qwen"]);
        capacity.insert("gpt".into(), 1);
        assert_eq!(new_work_owners_with(&owners, &capacity, &priority, fixture_owner), ["gpt"]);
    }

    #[test]
    fn unknown_owners_remain_excluded() {
        let owners = vec!["gpt".to_string(), "unregisteredbalancefixture".to_string()];
        let zero = HashMap::from([("gpt".into(), 0)]);
        assert!(new_work_owners(&owners, &zero, &[]).is_empty());
        assert!(new_work_owners_with(&owners, &zero, &[], fixture_owner).is_empty());
        let positive = HashMap::from([("gpt".into(), 1)]);
        assert_eq!(new_work_owners(&owners, &positive, &[]), vec!["gpt".to_string()]);
    }
}

/// Preview current dispatch without reserving a request or changing task ownership.
pub fn dispatch_snapshot(data: &std::path::Path, conversations: &std::path::Path,
    ready: &[String], capacity: &HashMap<String, u8>) -> std::io::Result<Board> {
    let mut view = Board::default();
    task_reservations::reserve(&data.join("task-reservations"), |active| {
        let (board, keys) = crate::tasks::load_dispatch_snapshot(conversations)
            .map_err(std::io::Error::other)?;
        view = dispatch_with_active(&board, ready, capacity, &keys, active);
        Ok(vec![])
    })?;
    Ok(view)
}

/// A request may work only on free tasks assigned or recommended to its local owner.
pub struct ClaimRequest<'a> {
    pub agent: &'a str,
    pub limit: usize,
    pub named: &'a HashSet<u32>,
}

pub fn request_claims(board: &Board, ready: &[String], capacity: &HashMap<String, u8>,
    keys: &BTreeMap<u32, String>, active: &[Claim], request: ClaimRequest<'_>) -> Vec<Claim> {
    let ClaimRequest { agent, limit, named } = request;
    let mut request_board = board.clone();
    assign_named_local(&mut request_board, agent, named, crate::agents::is_local_id(agent));
    let view = dispatch_with_active(&request_board, ready, capacity, keys, active);
    let view = crate::autocontinue::local_board(&view, &[agent.to_string()], &crate::prompt::here_slug());
    let mut tasks: Vec<_> = view.tasks.iter().filter(|task| {
        matches!(task.status, Status::Todo | Status::Doing)
            && task.owner.as_deref() == Some(agent)
    }).collect();
    tasks.sort_by_key(|task| {
        let newly_assigned = !board.tasks.iter().any(|original| {
            original.id == task.id && original.owner.as_deref() == Some(agent)
        });
        (newly_assigned, task.priority, std::cmp::Reverse(task.effort.weight()), task.id)
    });
    tasks.into_iter().take(limit).filter_map(|task| keys.get(&task.id).map(|key| Claim {
        task: Some(key.clone()), provider: agent.to_string(), effort: task.effort.weight(),
    })).collect()
}

fn assign_named_local(board: &mut Board, agent: &str, named: &HashSet<u32>, local: bool) {
    if local {
        for task in &mut board.tasks {
            if task.owner.is_none() && named.contains(&task.id) {
                task.owner = Some(agent.to_string());
            }
        }
    }
}

#[cfg(test)]
mod active_work_tests {
    use super::*;
    use crate::tasks::{Effort, Priority, Task};

    fn row(id: u32, owner: Option<&str>, effort: Effort) -> Task {
        Task { id, title: format!("Task {id}"), owner: owner.map(str::to_owned),
            status: if owner.is_some() { Status::Doing } else { Status::Todo },
            priority: Priority::Normal, effort, note: None, by: "human".into(), updated: 1 }
    }
    fn active(task: Option<&str>, effort: u64) -> Claim {
        Claim { task: task.map(str::to_owned), provider: "gpt".into(), effort }
    }
    #[test]
    fn provider_only_work_in_another_chat_changes_placement() {
        let board = Board { tasks: vec![row(1, None, Effort::Normal)], next: 2 };
        let ready = vec!["gpt".into(), "gemini".into()];
        assert_eq!(queue_with_active(&board, &ready, &HashMap::new(), &BTreeMap::new(),
            &[active(None, 3)])[0].1, "gemini");
    }
    #[test]
    fn active_assigned_effort_is_counted_once() {
        let board = Board { tasks: vec![row(1, Some("gpt"), Effort::Heavy),
            row(2, None, Effort::Normal)], next: 3 };
        let keys = BTreeMap::from([(1, "stable-a".into()), (2, "stable-b".into())]);
        let ready = vec!["gpt".into(), "gemini".into()];
        let capacity = HashMap::from([("gpt".into(), 100), ("gemini".into(), 30)]);
        assert_eq!(queue_with_active(&board, &ready, &capacity, &keys,
            &[active(Some("stable-a"), 3)])[0].1, "gpt");
    }
    #[test]
    fn active_task_is_excluded_after_its_display_number_changes() {
        let board = Board { tasks: vec![row(9, Some("gpt"), Effort::Heavy),
            row(2, None, Effort::Light)], next: 10 };
        let keys = BTreeMap::from([(9, "same-stable-key".into()), (2, "free-key".into())]);
        let ready = vec!["gpt".into(), "gemini".into()];
        let view = dispatch_with_active(&board, &ready, &HashMap::new(), &keys,
            &[active(Some("same-stable-key"), 3)]);
        assert!(view.tasks.iter().all(|task| task.id != 9));
        let claims = request_claims(&board, &ready, &HashMap::new(), &keys,
            &[active(Some("same-stable-key"), 3)], ClaimRequest {
                agent: "gemini", limit: usize::MAX, named: &HashSet::new(),
            });
        assert_eq!(claims.len(), 1);
        assert_eq!(claims[0].task.as_deref(), Some("free-key"));
    }
    #[test]
    fn local_fallback_claim_limit_keeps_high_priority_work_below_the_board_cutoff() {
        let mut board = Board { tasks: vec![], next: 31 };
        let mut keys = BTreeMap::new();
        for id in 1..=30 {
            let mut task = row(id, None, Effort::Normal);
            if id == 30 { task.priority = Priority::High; }
            board.tasks.push(task);
            keys.insert(id, format!("stable-{id}"));
        }
        let claims = request_claims(
            &board,
            &["gpt".into()],
            &HashMap::new(),
            &keys,
            &[],
            ClaimRequest {
                agent: "gpt",
                limit: crate::tasks::LOCAL_OPEN_IN_PROMPT,
                named: &HashSet::new(),
            },
        );
        assert_eq!(claims.len(), crate::tasks::LOCAL_OPEN_IN_PROMPT);
        assert!(claims.iter().any(|claim| claim.task.as_deref() == Some("stable-30")));
    }
    #[test]
    fn local_fallback_gets_only_light_or_explicitly_named_new_work() {
        let mut board = Board { tasks: vec![
            row(1, None, Effort::Heavy),
            row(2, None, Effort::Normal),
            row(3, None, Effort::Light),
            row(4, Some("gpt"), Effort::Heavy),
        ], next: 4 };
        let keys = BTreeMap::from([
            (1, "heavy".into()), (2, "normal".into()), (3, "light".into()), (4, "owned".into()),
        ]);
        let ready = vec!["gpt".into()];
        let assignments = plan_with_active_using(
            &board, &[0, 1, 2], &ready, &HashMap::new(), &keys, &[], |id| id == "gpt");
        assert_eq!(assignments, vec![(2, "gpt".into())]);

        assign_named_local(&mut board, "qwen", &HashSet::from([1]), true);
        assert_eq!(board.tasks[0].owner.as_deref(), Some("qwen"));
        assert!(board.tasks[1].owner.is_none(), "an unnamed normal task stays unassigned");
    }
    #[test]
    fn extreme_recorded_effort_does_not_overflow() {
        let board = Board { tasks: vec![row(1, Some("gpt"), Effort::Heavy),
            row(2, None, Effort::Light)], next: 3 };
        let ready = vec!["gpt".into(), "gemini".into()];
        assert_eq!(queue_with_active(&board, &ready, &HashMap::new(), &BTreeMap::new(),
            &[active(None, u64::MAX), active(None, u64::MAX)])[0].1, "gemini");
    }
}
