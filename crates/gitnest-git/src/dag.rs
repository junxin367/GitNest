use gitnest_core::{CommitGraphRow, CommitSummary, DagEdge};

pub const STASH_COLOR_INDEX: usize = usize::MAX;

/// 对齐原版 `historyGraph.ts`：
/// 1. Git `--date-order` 保证子提交排在父提交之前；
/// 2. 第一父提交继承当前轨道直至父提交到达，之后释放复用；
/// 3. `stash` 提交分配在独立轨道（最小轨道 >= 1）并使用独立紫红配色，不抢占主分支 0 号轨道。
pub fn layout_commit_dag(commits: Vec<CommitSummary>) -> Vec<CommitGraphRow> {
    #[derive(Clone)]
    struct LaneSlot {
        expected_hash: String,
        color_index: usize,
        is_stash: bool,
    }

    let mut active: Vec<Option<LaneSlot>> = Vec::new();
    let mut next_color: usize = 0;
    let mut rows = Vec::with_capacity(commits.len());

    for commit in commits {
        let is_stash = commit.is_stash || commit.stash_ref.is_some();
        let matching_non_stash: Vec<usize> = active
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                slot.as_ref()
                    .filter(|s| !s.is_stash && s.expected_hash == commit.hash)
                    .map(|_| idx)
            })
            .collect();
        let matching_all: Vec<usize> = active
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                slot.as_ref()
                    .filter(|s| s.expected_hash == commit.hash)
                    .map(|_| idx)
            })
            .collect();

        let (commit_lane, color_index) =
            if !is_stash && let Some(&first_lane) = matching_non_stash.first() {
                let color = active[first_lane].as_ref().map_or(0, |s| s.color_index);
                (first_lane, color)
            } else if is_stash {
                let lane = find_free_lane(&active, 1);
                ensure_lane_len(&mut active, lane);
                (lane, STASH_COLOR_INDEX)
            } else if let Some(&any_lane) = matching_all.first() {
                let min_free = find_free_lane(&active, 0);
                let lane = any_lane.min(min_free);
                ensure_lane_len(&mut active, lane);
                let color = allocate_color(&mut next_color);
                (lane, color)
            } else {
                let lane = find_free_lane(&active, 0);
                ensure_lane_len(&mut active, lane);
                let color = allocate_color(&mut next_color);
                (lane, color)
            };

        let mut merge_curves_in = Vec::new();
        for &arr_lane in &matching_all {
            if arr_lane == commit_lane {
                active[arr_lane] = None;
            } else if let Some(slot) = active[arr_lane].take() {
                merge_curves_in.push(DagEdge {
                    from_lane: arr_lane,
                    to_lane: commit_lane,
                    color_index: slot.color_index,
                });
            }
        }

        let active_vertical_lanes: Vec<(usize, usize)> = active
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                slot.as_ref()
                    .filter(|_| idx != commit_lane)
                    .map(|s| (idx, s.color_index))
            })
            .collect();

        let mut branch_curves_out = Vec::new();
        if commit.parent_hashes.is_empty() {
            if commit_lane < active.len() {
                active[commit_lane] = None;
            }
        } else {
            let first_parent = &commit.parent_hashes[0];
            if !is_stash
                && let Some(existing_lane) = active.iter().enumerate().position(|(idx, slot)| {
                    idx != commit_lane
                        && slot
                            .as_ref()
                            .is_some_and(|s| !s.is_stash && &s.expected_hash == first_parent)
                })
                && existing_lane < commit_lane
            {
                let target_color = active[existing_lane]
                    .as_ref()
                    .map_or(color_index, |s| s.color_index);
                active[commit_lane] = None;
                branch_curves_out.push(DagEdge {
                    from_lane: commit_lane,
                    to_lane: existing_lane,
                    color_index: target_color,
                });
            } else {
                ensure_lane_len(&mut active, commit_lane);
                active[commit_lane] = Some(LaneSlot {
                    expected_hash: first_parent.clone(),
                    color_index,
                    is_stash,
                });
            }

            for parent in commit.parent_hashes.iter().skip(1) {
                if !is_stash
                    && let Some((existing_lane, Some(slot))) =
                        active.iter().enumerate().find(|(_, slot)| {
                            slot.as_ref()
                                .is_some_and(|s| !s.is_stash && &s.expected_hash == parent)
                        })
                {
                    branch_curves_out.push(DagEdge {
                        from_lane: commit_lane,
                        to_lane: existing_lane,
                        color_index: slot.color_index,
                    });
                } else {
                    let new_lane = find_free_lane(&active, usize::from(is_stash));
                    ensure_lane_len(&mut active, new_lane);
                    let new_color = if is_stash {
                        STASH_COLOR_INDEX
                    } else {
                        allocate_color(&mut next_color)
                    };
                    active[new_lane] = Some(LaneSlot {
                        expected_hash: parent.clone(),
                        color_index: new_color,
                        is_stash,
                    });
                    branch_curves_out.push(DagEdge {
                        from_lane: commit_lane,
                        to_lane: new_lane,
                        color_index: new_color,
                    });
                }
            }
        }

        while matches!(active.last(), Some(None)) {
            active.pop();
        }

        let max_lanes = active.len().max(commit_lane + 1).max(
            merge_curves_in
                .iter()
                .chain(branch_curves_out.iter())
                .map(|e| e.from_lane.max(e.to_lane) + 1)
                .max()
                .unwrap_or(1),
        );

        rows.push(CommitGraphRow {
            commit,
            commit_lane,
            color_index,
            max_lanes,
            active_vertical_lanes,
            merge_curves_in,
            branch_curves_out,
        });
    }

    rows
}

fn find_free_lane<T>(active: &[Option<T>], min_lane: usize) -> usize {
    for (idx, slot) in active.iter().enumerate().skip(min_lane) {
        if slot.is_none() {
            return idx;
        }
    }
    active.len().max(min_lane)
}

fn ensure_lane_len<T: Clone>(active: &mut Vec<Option<T>>, lane: usize) {
    if active.len() <= lane {
        active.resize(lane + 1, None);
    }
}

fn allocate_color(next_color: &mut usize) -> usize {
    let c = *next_color;
    *next_color = next_color.wrapping_add(1);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_commit(hash: &str, parents: &[&str], is_stash: bool) -> CommitSummary {
        CommitSummary {
            hash: hash.to_string(),
            short_hash: hash.to_string(),
            subject: format!("commit {hash}"),
            author_name: "Dev".to_string(),
            author_email: "dev@gitnest.local".to_string(),
            authored_at: "2026-12-22T00:00:00Z".to_string(),
            parent_hashes: parents.iter().map(|p| (*p).to_string()).collect(),
            refs: Vec::new(),
            is_stash,
            stash_ref: is_stash.then(|| "stash@{0}".to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn computes_branch_and_merge_lanes_continuously() {
        let commits = vec![
            mk_commit("c4", &["c2", "c3"], false),
            mk_commit("c3", &["c1"], false),
            mk_commit("c2", &["c1"], false),
            mk_commit("c1", &[], false),
        ];
        let rows = layout_commit_dag(commits);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].commit_lane, 0);
        assert_eq!(rows[0].branch_curves_out.len(), 1);
        assert_eq!(rows[1].commit_lane, 1);
        assert_eq!(rows[3].commit_lane, 0);
        assert_eq!(rows[3].merge_curves_in.len(), 1);
        assert_eq!(rows[3].merge_curves_in[0].from_lane, 1);
        assert_eq!(rows[3].merge_curves_in[0].to_lane, 0);
    }

    #[test]
    fn places_stash_nodes_on_dedicated_non_zero_lane() {
        let commits = vec![
            mk_commit("s1", &["c2"], true),
            mk_commit("c2", &["c1"], false),
            mk_commit("c1", &[], false),
        ];
        let rows = layout_commit_dag(commits);
        assert_eq!(rows[0].commit_lane, 1);
        assert_eq!(rows[0].color_index, STASH_COLOR_INDEX);
        assert_eq!(rows[1].commit_lane, 0);
        assert_eq!(rows[1].merge_curves_in.len(), 1);
        assert_eq!(rows[1].merge_curves_in[0].color_index, STASH_COLOR_INDEX);
    }
}
