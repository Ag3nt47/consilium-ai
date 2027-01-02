//! Electoral routing: who gets a message that was sent to several AIs, decided by what was measured.
//!
//! Each measurement is a voter. It compares the AIs two by two and gives a point to the better one,
//! half a point to each when they are as good as equal. The voters are the right answers of the
//! evaluation suite, the person's own ratings, what a task costs, how long it takes, and how much
//! of the plan is left. A voter that does not know every candidate abstains. How much each vote
//! weighs depends on the message: for a light one cost and speed weigh more, for a heavy one being
//! right does, and then two AIs answer, so that one can check the other.
//!
//! It never decides without knowing: when neither the suite nor the person has judged all the
//! candidates on this kind of work, the message goes to everyone, as without this feature. It does
//! not touch a message that names an AI, a discussion, or anything Consilium started itself. Every
//! decision is kept with its votes (`decisions`), and no AI is told about it.

use crate::engine::Engine;
use crate::evals::Outcome;
use crate::eval_tasks::Verdict;
use crate::request_kind::{self, Kind, Weight};
use crate::store::now_ms;
use serde::Serialize;
use std::collections::BTreeMap;

/// The switch in `features::FLAGS`.
pub const SWITCH: &str = "electoral_routing";
/// Fewer than this say nothing about an AI.
const LEAST: u32 = 3;
/// An AI that is right less often than this does not stand. When that is all of them, all are asked.
const FLOOR: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Voter {
    RightAnswers,
    YourRatings,
    Cost,
    Speed,
    PlanLeft,
}

const VOTERS: [Voter; 5] = [Voter::RightAnswers, Voter::YourRatings, Voter::Cost, Voter::Speed, Voter::PlanLeft];

impl Voter {
    fn weight(self, weight: Weight) -> u32 {
        let [light, normal, heavy] = match self {
            Voter::RightAnswers => [2, 3, 4],
            Voter::YourRatings => [2, 3, 4],
            Voter::Cost => [3, 2, 1],
            Voter::Speed => [2, 1, 0],
            Voter::PlanLeft => [1, 1, 1],
        };
        match weight {
            Weight::Light => light,
            Weight::Normal => normal,
            Weight::Heavy => heavy,
        }
    }

    /// Whether more is better, and how far apart two values must be to count as different.
    fn sense(self) -> (bool, f64) {
        match self {
            Voter::RightAnswers | Voter::YourRatings => (true, 0.03),
            Voter::Cost | Voter::Speed => (false, 0.10),
            Voter::PlanLeft => (true, 0.05),
        }
    }

    fn judges_quality(self) -> bool {
        matches!(self, Voter::RightAnswers | Voter::YourRatings)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CostUnit {
    #[default]
    Tokens,
    Money,
}

/// What is known about one AI for one kind of work.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Known {
    pub right: u32,
    pub judged: u32,
    pub good: u32,
    pub rated: u32,
    /// For one task on average: tokens, or money when every candidate has a price.
    pub cost: Option<f64>,
    pub cost_unit: CostUnit,
    pub ms: Option<f64>,
    pub plan_left: Option<u8>,
}

impl Known {
    fn value(&self, voter: Voter) -> Option<f64> {
        // One lucky answer is not a hundred percent, so every rate starts from one in two.
        let rate = |good: u32, of: u32| (of >= LEAST).then(|| f64::from(good + 1) / f64::from(of + 2));
        match voter {
            Voter::RightAnswers => rate(self.right, self.judged),
            Voter::YourRatings => rate(self.good, self.rated),
            Voter::Cost => self.cost,
            Voter::Speed => self.ms,
            Voter::PlanLeft => self.plan_left.map(f64::from),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Vote {
    pub voter: Voter,
    pub weight: u32,
    /// What the voter knows about this AI.
    pub value: f64,
    /// Preserve what this comparison used even if prices change after the decision.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_unit: Option<CostUnit>,
    /// Points out of the number of the other candidates.
    pub points: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    pub agent: String,
    /// 0 to 1: the share of all points it could have won.
    pub score: f64,
    pub votes: Vec<Vote>,
    /// It is right too seldom to stand.
    pub below_floor: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Election {
    pub kind: Kind,
    pub weight: Weight,
    pub candidates: Vec<Candidate>,
    pub abstained: Vec<Voter>,
    /// Who answers. Everyone, when nothing could be decided.
    pub chosen: Vec<String>,
    pub decided: bool,
    pub why: String,
}

fn points(voter: Voter, mine: f64, other: f64) -> f64 {
    let (more_is_better, apart) = voter.sense();
    if (mine - other).abs() <= apart * mine.abs().max(other.abs()) {
        0.5
    } else if (mine > other) == more_is_better {
        1.0
    } else {
        0.0
    }
}

pub(crate) fn elect(kind: Kind, weight: Weight, known: &[(String, Known)]) -> Election {
    let everyone: Vec<String> = known.iter().map(|(agent, _)| agent.clone()).collect();
    let everyone_answers = |why: &str, abstained: Vec<Voter>, candidates: Vec<Candidate>| Election {
        kind, weight, candidates, abstained, chosen: everyone.clone(), decided: false, why: why.into(),
    };
    let (voting, abstained): (Vec<Voter>, Vec<Voter>) = VOTERS.into_iter()
        .partition(|voter| known.iter().all(|(_, known)| known.value(*voter).is_some()));
    if known.len() < 2 {
        return everyone_answers("Only one AI could answer.", abstained, vec![]);
    }
    let most = voting.iter().map(|voter| voter.weight(weight)).sum::<u32>() as f64 * (known.len() - 1) as f64;
    // The suite's word on who is good enough, or the person's where the suite has none.
    let judge = voting.iter().copied().find(|voter| voter.judges_quality());
    let rate = |known: &Known| judge.and_then(|judge| known.value(judge)).unwrap_or(1.0);
    let someone_is_good = known.iter().any(|(_, known)| rate(known) >= FLOOR);
    let mut candidates: Vec<Candidate> = known.iter().map(|(agent, mine)| {
        let votes: Vec<Vote> = voting.iter().map(|&voter| {
            let value = mine.value(voter).expect("a voter that votes knows everyone");
            let points = known.iter().filter(|(other, _)| other != agent)
                .map(|(_, other)| points(voter, value, other.value(voter).expect("and this one"))).sum();
            let cost_unit = (voter == Voter::Cost).then_some(mine.cost_unit);
            Vote { voter, weight: voter.weight(weight), value, cost_unit, points }
        }).collect();
        let won: f64 = votes.iter().map(|vote| vote.points * f64::from(vote.weight)).sum();
        Candidate {
            agent: agent.clone(), score: if most > 0.0 { won / most } else { 0.0 }, votes,
            below_floor: rate(mine) < FLOOR,
        }
    }).collect();
    // Between equals the one that is right more often goes first, then the council's order: the
    // sort is stable.
    let right = |candidate: &Candidate| candidate.votes.iter().find(|vote| Some(vote.voter) == judge).map_or(0.0, |vote| vote.value);
    candidates.sort_by(|a, b| a.below_floor.cmp(&b.below_floor).then(b.score.total_cmp(&a.score)).then(right(b).total_cmp(&right(a))));
    if judge.is_none() {
        return everyone_answers(
            &format!("Not every AI has {LEAST} judged answers for this kind of work yet, so nobody was left out."), abstained, candidates,
        );
    }
    // Among AIs that are all wrong most of the time, cheap and fast is no reason to ask only one.
    if !someone_is_good {
        return everyone_answers("None of these AIs is right half of the time at this kind of work, so nobody was left out.", abstained, candidates);
    }
    let seats = if weight == Weight::Heavy { 2 } else { 1 };
    if known.len() <= seats {
        return everyone_answers("A heavy request goes to two AIs, and there are no more than two.", abstained, candidates);
    }
    let chosen: Vec<String> = candidates.iter().take(seats).filter(|candidate| !candidate.below_floor).map(|candidate| candidate.agent.clone()).collect();
    let work = if kind == Kind::General { "general".to_string() } else { kind.name().to_string() };
    let why = format!("A {} request about {work} work: {} of {} points{}.", weight.name(),
        (candidates[0].score * 100.0).round(), 100,
        candidates.get(seats).map_or(String::new(), |next| format!(" for the first, {} for the best one left out", (next.score * 100.0).round())));
    Election { kind, weight, candidates, abstained, chosen, decided: true, why }
}

/// Everything measured about `agents` for this kind of work.
pub(crate) fn known(engine: &Engine, kind: Kind, agents: &[String]) -> Vec<(String, Known)> {
    let now = now_ms();
    let results: Vec<Outcome> = crate::evals::results(&engine.data, now).into_iter()
        .filter(|outcome| outcome.way == crate::evals::Way::Lean && kind.skills().contains(&outcome.skill)).collect();
    let ratings = crate::ratings::tallies(&engine.data, kind);
    let usage = crate::usage::load(&engine.data);
    let prices = crate::limits::prices(&engine.data);
    let priced = agents.iter().all(|agent| prices.contains_key(agent));
    // Cost and time are compared on the same tasks, or an AI given the longer ones would look dear.
    let shared = |outcome: &&Outcome| agents.iter().all(|agent| results.iter().any(|other| other.agent == *agent && other.task == outcome.task));
    agents.iter().map(|agent| {
        let mine: Vec<&Outcome> = results.iter().filter(|outcome| outcome.agent == *agent).collect();
        let judged: Vec<&&Outcome> = mine.iter().filter(|outcome| outcome.verdict != Verdict::ForPerson).collect();
        let same: Vec<&Outcome> = mine.iter().copied().filter(|outcome| shared(outcome)).collect();
        let average = |values: Vec<f64>| (values.len() >= LEAST as usize && values.len() == same.len()).then(|| values.iter().sum::<f64>() / values.len() as f64);
        let cost = average(same.iter().filter_map(|outcome| {
            let (read, written) = (outcome.input_tokens? as f64, outcome.output_tokens? as f64);
            Some(prices.get(agent).filter(|_| priced).map_or(read + written, |price| (read * price.read + written * price.written) / 1_000_000.0))
        }).collect());
        let tally = ratings.get(agent).copied().unwrap_or_default();
        (agent.clone(), Known {
            right: judged.iter().filter(|outcome| outcome.verdict == Verdict::Right).count() as u32, judged: judged.len() as u32,
            good: tally.good, rated: tally.of, cost,
            cost_unit: if priced { CostUnit::Money } else { CostUnit::Tokens },
            ms: average(same.iter().map(|outcome| outcome.ms as f64).collect()),
            plan_left: crate::usage::capacity(&usage, agent, now),
        })
    }).collect()
}

/// Who gets this message of the person's. `plain` is false for one that is a command's report, came
/// over a bridge or answers a question of Consilium's: those are not routed.
pub(crate) fn route(engine: &Engine, conversation: &str, text: &str, targets: Vec<String>, rounds: u32, plain: bool) -> Vec<String> {
    if !plain || rounds > 1 || targets.len() < 2 || !crate::features::is_on(&engine.data, SWITCH) || !crate::prompt::mentioned_agents(text).is_empty() {
        return targets;
    }
    // An AI that sits out anyway must not win, or nobody would answer.
    let standing: Vec<String> = targets.iter().filter(|id| crate::agents::by_id(id)
        .is_some_and(|agent| crate::limits::may_answer(&engine.data, &engine.store, conversation, agent))).cloned().collect();
    if standing.len() < 2 {
        return targets;
    }
    let (kind, weight) = request_kind::read(text);
    let election = elect(kind, weight, &known(engine, kind, &standing));
    crate::decisions::add(&engine.data, engine.ui.as_ref(), "routing", conversation, &election.chosen, &election.why, serde_json::to_value(&election).ok());
    if !election.decided {
        return targets;
    }
    crate::turn_facts::record(&engine.data, "route", serde_json::json!({
        "conversation": conversation, "agent": election.chosen[0], "work": kind.name(), "weight": weight.name(), "candidates": standing.len(),
    }));
    election.chosen
}

/// How an election for `text` among `targets` would go now. Nothing is sent and nothing is kept.
#[tauri::command]
pub async fn ballot_preview(state: tauri::State<'_, crate::AppState>, text: String, targets: Vec<String>) -> Result<Election, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || Ok(preview(&engine, &text, &targets))).await
}

fn preview(engine: &Engine, text: &str, targets: &[String]) -> Election {
    let (kind, weight) = request_kind::read(text);
    elect(kind, weight, &known(engine, kind, targets))
}

/// How sure the measurements are, for every kind of work: what an election would find.
#[tauri::command]
pub async fn ballot_view(state: tauri::State<'_, crate::AppState>, targets: Vec<String>) -> Result<BTreeMap<String, Election>, String> {
    let engine = state.engine.clone();
    crate::ui_request::blocking(move || {
        Ok([Kind::Code, Kind::Data, Kind::Reason, Kind::Writing, Kind::General].into_iter()
            .map(|kind| (kind.name().to_string(), elect(kind, Weight::Normal, &known(&engine, kind, &targets)))).collect())
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval_tasks::Skill;
    use crate::evals::tests::outcome;
    use crate::test_support::played;

    fn known(right: u32, judged: u32, cost: f64, ms: f64) -> Known {
        Known { right, judged, cost: Some(cost), ms: Some(ms), ..Default::default() }
    }

    fn two(a: Known, b: Known) -> Vec<(String, Known)> {
        vec![("claude".into(), a), ("gpt".into(), b)]
    }

    #[test]
    fn cost_votes_record_money_only_when_every_candidate_has_a_price() {
        for (both, unit, expected) in [(false, "tokens", 110.0), (true, "money", 12.5)] {
            let bench = crate::test_support::temp_engine("");
            let engine = &bench.engine;
            let ids = ["claude".to_string(), "gpt".to_string()];
            for agent in &ids {
                for number in 0..3 {
                    crate::evals::keep(&engine.data, &outcome(agent, Skill::Reason, number, Verdict::Right));
                }
            }
            // The fixture reads 100 tokens and writes 10. At these prices the task costs 12.50.
            let price = crate::limits::Price { read: 100_000.0, written: 250_000.0 };
            let mut limits = crate::limits::Limits::default();
            limits.prices.insert("claude".into(), price);
            if both {
                limits.prices.insert("gpt".into(), price);
            }
            std::fs::write(engine.data.join("limits.json"), serde_json::to_vec(&limits).unwrap()).unwrap();
            crate::features::set(&engine.data, crate::limits::SWITCH, true).unwrap();

            let result = elect(Kind::Reason, Weight::Normal, &super::known(engine, Kind::Reason, &ids));
            assert_eq!(result.candidates.len(), 2);
            for candidate in &result.candidates {
                let votes = serde_json::to_value(&candidate.votes).unwrap();
                let votes = votes.as_array().unwrap();
                let cost = votes.iter().find(|vote| vote["voter"] == "cost").unwrap();
                assert_eq!(cost["cost_unit"].as_str(), Some(unit));
                assert_eq!(cost["value"].as_f64(), Some(expected));
                assert!(votes.iter().filter(|vote| vote["voter"] != "cost").all(|vote| vote.get("cost_unit").is_none()));
            }
        }
    }

    #[test]
    fn nobody_is_left_out_before_everyone_was_judged() {
        let election = elect(Kind::Code, Weight::Light, &two(known(6, 6, 100.0, 100.0), known(2, 2, 1.0, 1.0)));
        assert!(!election.decided);
        assert_eq!(election.chosen, ["claude", "gpt"]);
        assert!(election.abstained.contains(&Voter::RightAnswers));
    }

    #[test]
    fn a_light_request_goes_to_the_cheaper_of_two_good_ais_and_a_heavier_one_to_the_better() {
        let field = || two(known(9, 10, 1_000.0, 4_000.0), known(8, 10, 300.0, 1_000.0));
        assert_eq!(elect(Kind::Data, Weight::Light, &field()).chosen, ["gpt"]);
        let mut rated = field();
        for (at, good) in [(0, 9), (1, 5)] {
            (rated[at].1.good, rated[at].1.rated) = (good, 10);
        }
        assert_eq!(elect(Kind::Data, Weight::Normal, &rated).chosen, ["claude"]);
    }

    #[test]
    fn cheap_and_wrong_never_wins() {
        let election = elect(Kind::Reason, Weight::Light, &two(known(9, 10, 5_000.0, 9_000.0), known(2, 10, 10.0, 10.0)));
        assert_eq!(election.chosen, ["claude"]);
        assert!(election.candidates.iter().find(|candidate| candidate.agent == "gpt").unwrap().below_floor);
    }

    /// Figures of two small models measured with the suite: the one that was never right was also
    /// the fastest, and it must not win for that.
    #[test]
    fn when_nobody_is_good_enough_everyone_is_asked() {
        let election = elect(Kind::Code, Weight::Light, &two(known(0, 6, 670.0, 3_900.0), known(2, 6, 680.0, 11_900.0)));
        assert!(!election.decided && election.why.contains("None of these AIs"), "{election:?}");
        assert_eq!(election.chosen, ["claude", "gpt"]);
    }

    #[test]
    fn equal_points_go_to_the_one_that_is_right_more_often() {
        // Three points for being right against two for cost and one for the plan.
        let mut field = two(known(6, 10, 100.0, 100.0), known(9, 10, 120.0, 100.0));
        (field[0].1.plan_left, field[1].1.plan_left) = (Some(90), Some(40));
        let election = elect(Kind::Code, Weight::Normal, &field);
        assert!((election.candidates[0].score - 0.5).abs() < 1e-9, "{election:?}");
        assert_eq!(election.chosen, ["gpt"]);
    }

    #[test]
    fn a_heavy_request_gets_two_ais_and_equals_keep_the_councils_order() {
        let mut field = two(known(8, 10, 100.0, 100.0), known(8, 10, 100.0, 100.0));
        assert_eq!(elect(Kind::Code, Weight::Heavy, &field).chosen.len(), 2);
        assert!(!elect(Kind::Code, Weight::Heavy, &field).decided);
        field.push(("gemini".into(), known(8, 10, 100.0, 100.0)));
        assert_eq!(elect(Kind::Code, Weight::Heavy, &field).chosen, ["claude", "gpt"]);
        assert_eq!(elect(Kind::Code, Weight::Normal, &field).chosen, ["claude"]);
        let all = elect(Kind::Code, Weight::Normal, &field);
        assert!(all.candidates.iter().all(|candidate| (candidate.score - 0.5).abs() < 1e-9), "equals share the points");
    }

    /// Through a real send: without the switch both answer, with it only the elected one, and a
    /// message that names an AI or opens a discussion is left alone.
    #[tokio::test]
    async fn a_message_to_several_goes_to_the_one_that_was_measured_best() {
        let bench = played(r#"{"members":["claude","gpt"]}"#, |ai, _| format!("{ai} answers"));
        let engine = &bench.engine;
        for number in 0..4 {
            crate::evals::keep(&engine.data, &outcome("claude", Skill::Reason, number, Verdict::Right));
            crate::evals::keep(&engine.data, &outcome("gpt", Skill::Reason, number, Verdict::Wrong));
        }
        let both = || vec!["claude".to_string(), "gpt".into()];
        let ask = async |text: &str, rounds: u32| {
            let conv = engine.store.create("Route").unwrap().id;
            let sent = engine.send(&conv, text, both(), rounds).unwrap();
            bench.until(|events| events.iter().any(|event| event.conversation == conv && event.sender == "claude")).await;
            bench.idle(&conv).await;
            sent.to
        };
        let question = "How many buses do we need?";
        assert_eq!(ask(question, 1).await, both(), "off: as before");
        crate::features::set(&engine.data, SWITCH, true).unwrap();
        crate::features::set(&engine.data, "turn_facts", true).unwrap();
        assert_eq!(ask(question, 1).await, ["claude"]);
        assert_eq!(ask(question, 2).await, both(), "a discussion needs its members");
        assert_eq!(ask("@gpt @claude how many buses do we need?", 1).await.len(), 2, "who is named answers");
        assert_eq!(ask("Rewrite this email", 1).await, both(), "nothing was measured about writing");
        let traces = crate::decisions::all(&engine.data);
        assert_eq!(traces.iter().map(|trace| trace.ballot.as_ref().unwrap()["decided"].as_bool().unwrap()).collect::<Vec<_>>(), [true, false]);
        assert!(!serde_json::to_string(&traces).unwrap().contains("buses"), "a trace holds nothing that was asked");
        let route = crate::turn_facts::since(&engine.data, 0).into_iter().find(|fact| fact.kind == "route").unwrap();
        assert_eq!((route.fields["agent"].as_str(), route.fields["work"].as_str()), (Some("claude"), Some("reason")));
    }
}
