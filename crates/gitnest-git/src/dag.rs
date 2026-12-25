use gitnest_core::{CommitGraphRow, CommitSummary, DagEdge};

/// 计算连续提交历史 2D 拓扑图谱轨道（区分分支、合并收敛曲线与 Stash 节点）
pub fn layout_commit_dag(commits: Vec<CommitSummary>) -> Vec<CommitGraphRow> {
    let mut active: Vec<Option<(String, usize)>> = Vec::new();
    let mut next_color: usize = 0;
    let mut rows = Vec::with_capacity(commits.len());

    for commit in commits {
        let matching: Vec<usize> = active
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                slot.as_ref()
                    .filter(|(expected, _)| expected == &commit.hash)
                    .map(|_| idx)
            })
            .collect();

        let (commit_lane, color_index) = if let Some(&first_lane) = matching.first() {
            let color = active[first_lane].as_ref().map_or(0, |(_, c)| *c);
            (first_lane, color)
        } else {
            allocate_lane(&mut active, commit.hash.clone(), &mut next_color)
        };

        let mut merge_curves_in = Vec::new();
        for &dup_lane in matching.iter().skip(1) {
            if let Some((_, lane_color)) = active[dup_lane].take() {
                merge_curves_in.push(DagEdge {
                    from_lane: dup_lane,
                    to_lane: commit_lane,
                    color_index: lane_color,
                });
            }
        }

        let active_vertical_lanes: Vec<(usize, usize)> = active
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| {
                slot.as_ref()
                    .filter(|_| idx != commit_lane)
                    .map(|(_, col)| (idx, *col))
            })
            .collect();

        let mut branch_curves_out = Vec::new();
        if commit.parent_hashes.is_empty() {
            active[commit_lane] = None;
        } else {
            let first_parent = &commit.parent_hashes[0];
            if let Some(existing_lane) = active
                .iter()
                .enumerate()
                .position(|(idx, slot)| {
                    idx != commit_lane
                        && slot.as_ref().is_some_and(|(h, _)| h == first_parent)
                })
                && existing_lane < commit_lane
            {
                let target_color = active[existing_lane].as_ref().map_or(color_index, |(_, c)| *c);
                active[commit_lane] = None;
                branch_curves_out.push(DagEdge {
                    from_lane: commit_lane,
                    to_lane: existing_lane,
                    color_index: target_color,
                });
            } else {
                active[commit_lane] = Some((first_parent.clone(), color_index));
            }

            for parent in commit.parent_hashes.iter().skip(1) {
                if let Some((existing_lane, Some((_, p_color)))) = active
                    .iter()
                    .enumerate()
                    .find(|(_, slot)| slot.as_ref().is_some_and(|(h, _)| h == parent))
                {
                    branch_curves_out.push(DagEdge {
                        from_lane: commit_lane,
                        to_lane: existing_lane,
                        color_index: *p_color,
                    });
                } else {
                    let (new_lane, new_color) =
                        allocate_lane(&mut active, parent.clone(), &mut next_color);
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

        let max_lanes = active
            .len()
            .max(commit_lane + 1)
            .max(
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

fn allocate_lane(
    active: &mut Vec<Option<(String, usize)>>,
    expected_hash: String,
    next_color: &mut usize,
) -> (usize, usize) {
    let color = *next_color;
    *next_color = next_color.wrapping_add(1);
    if let Some(empty_idx) = active.iter().position(Option::is_none) {
        active[empty_idx] = Some((expected_hash, color));
        (empty_idx, color)
    } else {
        active.push(Some((expected_hash, color)));
        (active.len() - 1, color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_commit(hash: &str, parents: &[&str]) -> CommitSummary {
        CommitSummary {
            hash: hash.to_string(),
            short_hash: hash.to_string(),
            subject: format!("commit {hash}"),
            author_name: "Dev".to_string(),
            author_email: "dev@example.com".to_string(),
            authored_at: "2026-12-22T00:00:00Z".to_string(),
            parent_hashes: parents.iter().map(|p| (*p).to_string()).collect(),
            refs: Vec::new(),
            is_stash: false,
        }
    }

    #[test]
    fn computes_branch_and_merge_lanes_continuously() {
        let commits = vec![
            mk_commit("c4", &["c2", "c3"]),
            mk_commit("c3", &["c1"]),
            mk_commit("c2", &["c1"]),
            mk_commit("c1", &[]),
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
}
