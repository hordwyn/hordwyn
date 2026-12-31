//! Campaign blocks (part 2 of #28, DEC-978, DEC-980, DEC-984): generic building blocks a
//! campaign sheet combines. A **ladder** maps a play's result to a number of steps (the row of
//! the highest threshold the result reaches) and keeps a log of the game numbers per row; a
//! **track** is a graph of stations joined by paths of steps; the group spends each play's
//! steps one by one where it likes, split across branches if it wants, as long as every
//! step placed stays connected to the start through stations reached; a step may carry a
//! reward; reaching a station clears it and **unlocks** what the maker set (modules of the
//! per-game sheet, checklist items, or a plain label); a **checklist** groups items ticked by
//! stations or by hand (an achievement), and an item may unlock in turn. Everything unlocked
//! applies from the next play on. Nothing here knows a game. The state of a campaign is
//! always computed from its plays in order ([`progress`]), so undoing a play moves back.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::def::{DefError, Labels, valid_key};
use crate::num::Num;

/// Most rows, stations, paths and checklist items of one block.
pub const MAX_BLOCK: usize = 200;
/// Most steps of one ladder row or one path.
pub const MAX_STEPS: u32 = 1000;

/// One row of a ladder: results from `at` on (up to the next row) move `steps`. A row
/// without a label shows its threshold; rows may be spaced unevenly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LadderRow {
    pub at: Num,
    #[serde(default)]
    pub label: Labels,
    pub steps: u32,
}

/// A result mapped to steps by thresholds (rows in any order; the highest reached counts).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ladder {
    pub rows: Vec<LadderRow>,
}

/// What a station or a checklist item opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Unlock {
    /// A module of the per-game sheet, available from the next play on.
    Module { key: String },
    /// A checklist item, ticked.
    Item { key: String },
    /// A plain achievement in words.
    Label { label: Labels },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Station {
    pub key: String,
    pub label: Labels,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<Labels>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlocks: Vec<Unlock>,
}

/// A reward on one step of a path (counted from the path's start, 1 to its steps).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepReward {
    pub at: u32,
    pub label: Labels,
}

/// A path of `steps` dots from one station to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Path {
    pub from: String,
    pub to: String,
    pub steps: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rewards: Vec<StepReward>,
}

/// Stations joined by paths; the campaign starts at `start` (reached from the beginning).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub start: String,
    pub stations: Vec<Station>,
    pub paths: Vec<Path>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChecklistItem {
    pub key: String,
    pub label: Labels,
    /// What ticking it opens (an achievement ticked by hand, or by a station).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlocks: Vec<Unlock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChecklistGroup {
    pub key: String,
    pub label: Labels,
    pub items: Vec<ChecklistItem>,
}

/// The blocks of a campaign sheet; each may be left out.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignBlocks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ladder: Option<Ladder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checklist: Vec<ChecklistGroup>,
}

fn err(code: &str, path: impl Into<String>) -> DefError {
    DefError {
        code: code.into(),
        path: path.into(),
        formula: None,
    }
}

fn check_unlocks(
    unlocks: &[Unlock],
    items: &BTreeSet<&str>,
    modules: Option<&BTreeSet<String>>,
    path: &str,
) -> Result<(), DefError> {
    for u in unlocks {
        match u {
            Unlock::Item { key } if !items.contains(key.as_str()) => {
                return Err(err("unlock_unknown", path));
            }
            Unlock::Module { key } if modules.is_some_and(|m| !m.contains(key)) => {
                return Err(err("unlock_unknown", path));
            }
            Unlock::Label { label } if label.is_empty() => {
                return Err(err("label_missing", path));
            }
            _ => {}
        }
    }
    Ok(())
}

impl CampaignBlocks {
    /// The keys of the checklist items.
    #[must_use]
    pub fn items(&self) -> BTreeSet<&str> {
        self.checklist
            .iter()
            .flat_map(|g| g.items.iter().map(|i| i.key.as_str()))
            .collect()
    }

    fn item(&self, key: &str) -> Option<&ChecklistItem> {
        self.checklist
            .iter()
            .flat_map(|g| g.items.iter())
            .find(|i| i.key == key)
    }

    /// # Errors
    /// The first rule a block breaks. `modules`: the keys of the per-game sheet's modules
    /// (an unlock of an unknown module is refused); `None` checks nothing about them.
    pub fn validate(&self, modules: Option<&BTreeSet<String>>) -> Result<(), DefError> {
        if self.ladder.is_none() && self.track.is_none() && self.checklist.is_empty() {
            return Err(err("campaign_empty", "campaign"));
        }
        if let Some(l) = &self.ladder {
            if l.rows.is_empty() || l.rows.len() > MAX_BLOCK {
                return Err(err("ladder_rows", "ladder"));
            }
            let mut seen = BTreeSet::new();
            for (n, r) in l.rows.iter().enumerate() {
                if !seen.insert(r.at) {
                    return Err(err("ladder_twice", format!("ladder.{n}")));
                }
                if r.steps > MAX_STEPS {
                    return Err(err("ladder_row", format!("ladder.{n}")));
                }
            }
        }
        let mut keys = BTreeSet::new();
        let items = self.items();
        for g in &self.checklist {
            for k in std::iter::once(&g.key).chain(g.items.iter().map(|i| &i.key)) {
                if !valid_key(k) {
                    return Err(err("key_invalid", format!("checklist.{k}")));
                }
                if !keys.insert(k.as_str()) {
                    return Err(err("key_twice", format!("checklist.{k}")));
                }
            }
            for i in &g.items {
                check_unlocks(&i.unlocks, &items, modules, &format!("checklist.{}", i.key))?;
            }
        }
        if items.len() > MAX_BLOCK {
            return Err(err("checklist_items", "checklist"));
        }
        if let Some(t) = &self.track {
            if t.stations.is_empty() || t.stations.len() > MAX_BLOCK || t.paths.len() > MAX_BLOCK {
                return Err(err("track_size", "track"));
            }
            let mut stations = BTreeSet::new();
            for s in &t.stations {
                if !valid_key(&s.key) || s.label.is_empty() {
                    return Err(err("key_invalid", format!("track.{}", s.key)));
                }
                if !stations.insert(s.key.as_str()) || keys.contains(s.key.as_str()) {
                    return Err(err("key_twice", format!("track.{}", s.key)));
                }
                check_unlocks(&s.unlocks, &items, modules, &format!("track.{}", s.key))?;
            }
            if !stations.contains(t.start.as_str()) {
                return Err(err("track_start", "track.start"));
            }
            let mut pairs = BTreeSet::new();
            for p in &t.paths {
                if !stations.contains(p.from.as_str()) || !stations.contains(p.to.as_str()) {
                    return Err(err("path_unknown", format!("track.{}", p.from)));
                }
                if p.steps == 0 || p.steps > MAX_STEPS || p.from == p.to {
                    return Err(err("path_steps", format!("track.{}", p.from)));
                }
                if !pairs.insert((p.from.as_str(), p.to.as_str())) {
                    return Err(err("path_twice", format!("track.{}", p.from)));
                }
                if p.rewards
                    .iter()
                    .any(|r| r.at == 0 || r.at > p.steps || r.label.is_empty())
                {
                    return Err(err("reward_invalid", format!("track.{}", p.from)));
                }
            }
        }
        Ok(())
    }

    /// The ladder row a result lands in: the highest threshold it reaches (the result
    /// rounded down to a threshold).
    #[must_use]
    pub fn row_of(&self, result: Num) -> Option<usize> {
        let l = self.ladder.as_ref()?;
        l.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.at <= result)
            .max_by_key(|(_, r)| r.at)
            .map(|(n, _)| n)
    }
}

/// One step on the track: the path (its position in the track's paths) and the step on
/// it, counted from its start (1 to the path's steps).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Dot {
    pub path: usize,
    pub step: u32,
}

/// One play of a campaign, in order: its result and the steps the group placed for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignPlay {
    pub id: String,
    pub result: Num,
    pub placed: Vec<Dot>,
}

/// What one play did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlayStep {
    pub id: String,
    /// The play's number in the campaign (1, 2, ...).
    pub number: u32,
    pub result: Num,
    /// The ladder row it landed in.
    pub row: Option<usize>,
    pub steps: u32,
    /// The steps placed for it (a step that broke the rules is left out).
    pub placed: Vec<Dot>,
    /// Steps still to place.
    pub open: u32,
    /// Stations it reached.
    pub reached: Vec<String>,
}

/// The state of a campaign after its plays.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CampaignState {
    pub plays: Vec<PlayStep>,
    /// Per ladder row, the numbers of the plays that landed in it.
    pub ladder: Vec<Vec<u32>>,
    /// Every step placed.
    pub placed: BTreeSet<Dot>,
    /// Stations reached, with the number of the play that reached them (0: the start).
    pub reached: BTreeMap<String, u32>,
    /// Modules unlocked, with the number of the first play they count in.
    pub modules: BTreeMap<String, u32>,
    /// Checklist items ticked (by a station or by hand), with the number of the first play
    /// they apply to.
    pub ticked: BTreeMap<String, u32>,
    /// Achievements in words that stations or items unlocked, with the first play they
    /// apply to.
    pub labels: Vec<(u32, Labels)>,
    /// Rewards of the steps placed, with the play that placed them.
    pub rewards: Vec<(u32, Labels)>,
    /// The steps that may be placed next.
    pub reachable: Vec<Dot>,
}

impl CampaignState {
    /// The modules a play with `number` may count (unlocked before it).
    #[must_use]
    pub fn modules_for(&self, number: u32) -> BTreeSet<String> {
        self.modules
            .iter()
            .filter(|(_, from)| **from <= number)
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// The oldest play with steps still to place.
    #[must_use]
    pub fn open_play(&self) -> Option<&PlayStep> {
        self.plays.iter().find(|p| p.open > 0)
    }
}

struct Walk<'a> {
    blocks: &'a CampaignBlocks,
    st: CampaignState,
}

impl Walk<'_> {
    /// Apply unlocks that take effect from play `from` on.
    fn unlock(&mut self, unlocks: &[Unlock], from: u32) {
        for u in unlocks {
            match u {
                Unlock::Module { key } => {
                    self.st.modules.entry(key.clone()).or_insert(from);
                }
                Unlock::Item { key } => self.tick(key, from),
                Unlock::Label { label } => self.st.labels.push((from, label.clone())),
            }
        }
    }

    /// Tick an item (once); its own unlocks follow.
    fn tick(&mut self, key: &str, from: u32) {
        if self.st.ticked.contains_key(key) {
            return;
        }
        self.st.ticked.insert(key.to_string(), from);
        let unlocks = self
            .blocks
            .item(key)
            .map(|i| i.unlocks.clone())
            .unwrap_or_default();
        self.unlock(&unlocks, from);
    }

    fn reachable(&self, d: Dot) -> bool {
        let Some(t) = &self.blocks.track else {
            return false;
        };
        let Some(p) = t.paths.get(d.path) else {
            return false;
        };
        if d.step == 0 || d.step > p.steps || self.st.placed.contains(&d) {
            return false;
        }
        if d.step == 1 {
            self.st.reached.contains_key(&p.from)
        } else {
            self.st.placed.contains(&Dot {
                path: d.path,
                step: d.step - 1,
            })
        }
    }

    /// Place a step for play `number`; reaching a station clears it.
    fn place(&mut self, d: Dot, number: u32, reached: &mut Vec<String>) {
        let Some(t) = &self.blocks.track else { return };
        let p = &t.paths[d.path];
        self.st.placed.insert(d);
        for r in p.rewards.iter().filter(|r| r.at == d.step) {
            self.st.rewards.push((number, r.label.clone()));
        }
        if d.step == p.steps && !self.st.reached.contains_key(&p.to) {
            let to = p.to.clone();
            self.st.reached.insert(to.clone(), number);
            reached.push(to.clone());
            let unlocks = t
                .stations
                .iter()
                .find(|s| s.key == to)
                .map(|s| s.unlocks.clone())
                .unwrap_or_default();
            self.unlock(&unlocks, number + 1);
        }
    }

    fn all_reachable(&self) -> Vec<Dot> {
        let Some(t) = &self.blocks.track else {
            return Vec::new();
        };
        t.paths
            .iter()
            .enumerate()
            .flat_map(|(n, p)| (1..=p.steps).map(move |s| Dot { path: n, step: s }))
            .filter(|d| self.reachable(*d))
            .collect()
    }
}

/// The campaign's state after `plays` (oldest first, each with the steps placed for it),
/// with the checklist items ticked by hand (`item` to the number of plays logged when it was
/// ticked: it applies from the next play on).
#[must_use]
pub fn progress(
    blocks: &CampaignBlocks,
    plays: &[CampaignPlay],
    by_hand: &BTreeMap<String, u32>,
) -> CampaignState {
    let mut w = Walk {
        blocks,
        st: CampaignState {
            ladder: vec![Vec::new(); blocks.ladder.as_ref().map_or(0, |l| l.rows.len())],
            ..CampaignState::default()
        },
    };
    if let Some(t) = &blocks.track {
        w.st.reached.insert(t.start.clone(), 0);
    }
    for (i, p) in plays.iter().enumerate() {
        let number = u32::try_from(i + 1).unwrap_or(u32::MAX);
        // achievements ticked by hand before this play apply to it
        for (k, n) in by_hand.iter().filter(|(_, n)| **n == number - 1) {
            w.tick(k, n + 1);
        }
        let row = blocks.row_of(p.result);
        let steps = row
            .and_then(|r| blocks.ladder.as_ref().map(|l| l.rows[r].steps))
            .unwrap_or(0);
        if let Some(r) = row {
            w.st.ladder[r].push(number);
        }
        let mut step = PlayStep {
            id: p.id.clone(),
            number,
            result: p.result,
            row,
            steps,
            ..PlayStep::default()
        };
        for d in &p.placed {
            if u32::try_from(step.placed.len()).unwrap_or(u32::MAX) >= steps {
                break;
            }
            if w.reachable(*d) {
                w.place(*d, number, &mut step.reached);
                step.placed.push(*d);
            }
        }
        step.open = steps.saturating_sub(u32::try_from(step.placed.len()).unwrap_or(steps));
        w.st.plays.push(step);
    }
    // ticks after the last play apply from the next one
    let last = u32::try_from(plays.len()).unwrap_or(u32::MAX);
    for (k, n) in by_hand.iter().filter(|(_, n)| **n >= last) {
        w.tick(k, n + 1);
    }
    w.st.reachable = w.all_reachable();
    // nothing left to step on: the open steps are lost, not waiting
    if w.st.reachable.is_empty() {
        for p in &mut w.st.plays {
            p.open = 0;
        }
    }
    w.st
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(s: &str) -> Labels {
        Labels::from([("en".to_string(), s.to_string())])
    }

    fn n(s: &str) -> Num {
        Num::parse(s).unwrap()
    }

    fn row(at: &str, steps: u32) -> LadderRow {
        LadderRow {
            at: n(at),
            label: l(at),
            steps,
        }
    }

    /// An unevenly spaced ladder with a row of the maker's own without a label.
    fn ladder() -> Ladder {
        let mut rows = vec![
            row("0", 1),
            row("100", 2),
            row("120", 3),
            row("140", 4),
            row("300", 10),
        ];
        rows.push(LadderRow {
            at: n("200"),
            label: Labels::new(),
            steps: 6,
        });
        Ladder { rows }
    }

    /// start -3- a (unlocks module m1; a reward on step 2) ; start -2- b (unlocks item i1 and
    /// a label) ; a -2- c. Checklist: i1, and i2 (by hand) which unlocks module m2.
    fn blocks() -> CampaignBlocks {
        let st = |k: &str, unlocks: Vec<Unlock>| Station {
            key: k.into(),
            label: l(k),
            note: None,
            unlocks,
        };
        let path = |a: &str, b: &str, s: u32, rewards: Vec<StepReward>| Path {
            from: a.into(),
            to: b.into(),
            steps: s,
            rewards,
        };
        CampaignBlocks {
            ladder: Some(ladder()),
            track: Some(Track {
                start: "start".into(),
                stations: vec![
                    st("start", vec![]),
                    st("a", vec![Unlock::Module { key: "m1".into() }]),
                    st(
                        "b",
                        vec![
                            Unlock::Item { key: "i1".into() },
                            Unlock::Label { label: l("Way b") },
                        ],
                    ),
                    st("c", vec![]),
                ],
                paths: vec![
                    path(
                        "start",
                        "a",
                        3,
                        vec![StepReward {
                            at: 2,
                            label: l("A token"),
                        }],
                    ),
                    path("start", "b", 2, vec![]),
                    path("a", "c", 2, vec![]),
                ],
            }),
            checklist: vec![ChecklistGroup {
                key: "g1".into(),
                label: l("Group 1"),
                items: vec![
                    ChecklistItem {
                        key: "i1".into(),
                        label: l("Item 1"),
                        unlocks: vec![],
                    },
                    ChecklistItem {
                        key: "i2".into(),
                        label: l("Item 2"),
                        unlocks: vec![Unlock::Module { key: "m2".into() }],
                    },
                ],
            }],
        }
    }

    fn d(path: usize, step: u32) -> Dot {
        Dot { path, step }
    }

    fn play(i: usize, result: &str, placed: Vec<Dot>) -> CampaignPlay {
        CampaignPlay {
            id: format!("p{i}"),
            result: n(result),
            placed,
        }
    }

    #[test]
    fn a_result_is_rounded_down_to_a_row_and_logged() {
        let b = blocks();
        b.validate(None).unwrap();
        let rows = &b.ladder.as_ref().unwrap().rows;
        assert_eq!(
            rows[b.row_of(n("128")).unwrap()].label["en"],
            "120",
            "128 -> the 120 row"
        );
        assert_eq!(
            rows[b.row_of(n("149")).unwrap()].steps,
            4,
            "149 -> the 140 row -> 4 steps"
        );
        assert_eq!(
            rows[b.row_of(n("250")).unwrap()].at,
            n("200"),
            "a row without a label"
        );
        assert_eq!(b.row_of(n("99")), Some(0));
        let plays = [
            play(0, "128", vec![]),
            play(1, "125", vec![]),
            play(2, "20", vec![]),
        ];
        let st = progress(&b, &plays, &BTreeMap::new());
        assert_eq!(st.ladder[2], [1, 2], "the 120 row logs games 1 and 2");
        assert_eq!(st.ladder[0], [3]);
        assert_eq!(st.plays[0].open, 3);
    }

    /// Steps are spent freely, split across two branches in one play, connected to the start;
    /// a step that is not connected is left out; a step's reward is kept.
    #[test]
    fn steps_split_across_branches_and_stay_connected() {
        let b = blocks();
        // 149: 4 steps: two toward a (the second has the reward), two to b (reached)
        let p = play(0, "149", vec![d(0, 1), d(0, 2), d(1, 1), d(1, 2)]);
        let st = progress(&b, &[p], &BTreeMap::new());
        assert_eq!(st.plays[0].placed.len(), 4);
        assert_eq!(st.plays[0].open, 0);
        assert_eq!(st.reached.get("b"), Some(&1));
        assert_eq!(st.rewards, [(1, l("A token"))]);
        assert!(st.ticked.contains_key("i1"), "b ticks i1");
        assert_eq!(st.labels, [(2, l("Way b"))]);
        assert_eq!(st.reachable, [d(0, 3)]);
        // a step with a gap before it is not placed and stays open
        let gap = play(0, "149", vec![d(0, 2), d(0, 1)]);
        let st = progress(&b, &[gap], &BTreeMap::new());
        assert_eq!(st.plays[0].placed, [d(0, 1)]);
        assert_eq!(st.plays[0].open, 3);
        // a path out of a station not reached yet cannot be stepped on
        let far = play(0, "149", vec![d(2, 1)]);
        assert!(progress(&b, &[far], &BTreeMap::new()).placed.is_empty());
    }

    /// A station's module counts only from the next play on; with one step per play the
    /// station three steps away is reached by the third play; undo moves back.
    #[test]
    fn a_station_unlocks_a_module_for_the_next_play() {
        let b = blocks();
        let plays: Vec<CampaignPlay> = (1..=3_u32)
            .map(|s| play(s as usize, "10", vec![d(0, s)]))
            .collect();
        let st = progress(&b, &plays[..2], &BTreeMap::new());
        assert!(st.modules.is_empty());
        let st = progress(&b, &plays, &BTreeMap::new());
        assert_eq!(st.reached.get("a"), Some(&3));
        assert_eq!(st.modules.get("m1"), Some(&4));
        assert!(
            st.modules_for(3).is_empty(),
            "not in the play that reached it"
        );
        assert!(st.modules_for(4).contains("m1"));
        // undo of the third play: back where it was, the ladder log too
        let st = progress(&b, &plays[..2], &BTreeMap::new());
        assert!(!st.reached.contains_key("a"));
        assert_eq!(st.placed.len(), 2);
        assert_eq!(st.ladder[0], [1, 2]);
    }

    /// An achievement ticked by hand after the second play opens a module from the third on;
    /// an item without unlocks only shows as ticked (it changes rules, not the sheet).
    #[test]
    fn a_hand_ticked_achievement_unlocks_from_the_next_play() {
        let b = blocks();
        let plays = vec![
            play(1, "10", vec![]),
            play(2, "10", vec![]),
            play(3, "10", vec![]),
        ];
        let hand = BTreeMap::from([("i2".to_string(), 2_u32)]);
        let st = progress(&b, &plays, &hand);
        assert_eq!(st.ticked.get("i2"), Some(&3));
        assert_eq!(st.modules.get("m2"), Some(&3));
        assert!(!st.modules_for(2).contains("m2"));
        let only = BTreeMap::from([("i1".to_string(), 0_u32)]);
        let st = progress(&b, &plays, &only);
        assert_eq!(st.ticked.get("i1"), Some(&1));
        assert!(st.modules.is_empty());
        // ticked after the last play: from the next one
        let late = BTreeMap::from([("i2".to_string(), 3_u32)]);
        assert_eq!(progress(&b, &plays, &late).modules.get("m2"), Some(&4));
    }

    #[test]
    fn blocks_are_checked() {
        let mut b = blocks();
        b.track.as_mut().unwrap().paths.push(Path {
            from: "a".into(),
            to: "nowhere".into(),
            steps: 1,
            rewards: vec![],
        });
        assert_eq!(b.validate(None).unwrap_err().code, "path_unknown");
        let mut b = blocks();
        b.track.as_mut().unwrap().stations[1]
            .unlocks
            .push(Unlock::Item { key: "zz".into() });
        assert_eq!(b.validate(None).unwrap_err().code, "unlock_unknown");
        let b = blocks();
        let modules = BTreeSet::from(["m1".to_string()]);
        assert_eq!(
            b.validate(Some(&modules)).unwrap_err().code,
            "unlock_unknown",
            "m2 is not a module"
        );
        assert_eq!(
            CampaignBlocks::default().validate(None).unwrap_err().code,
            "campaign_empty"
        );
        let mut b = blocks();
        b.ladder.as_mut().unwrap().rows.push(row("0", 1));
        assert_eq!(b.validate(None).unwrap_err().code, "ladder_twice");
        let mut b = blocks();
        b.track.as_mut().unwrap().paths[1].rewards.push(StepReward {
            at: 9,
            label: l("x"),
        });
        assert_eq!(b.validate(None).unwrap_err().code, "reward_invalid");
        // the end of the track: nothing left to step on, the steps are lost
        let all = vec![
            d(0, 1),
            d(0, 2),
            d(0, 3),
            d(1, 1),
            d(1, 2),
            d(2, 1),
            d(2, 2),
        ];
        let st = progress(&blocks(), &[play(0, "300", all)], &BTreeMap::new());
        assert_eq!(st.reachable, Vec::<Dot>::new());
        assert_eq!(st.plays[0].open, 0);
    }
}
