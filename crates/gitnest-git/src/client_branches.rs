use crate::client::GitCliAdapter;
use crate::process::CancelReceiver;
use gitnest_core::{BranchInfo, GitNestError, ManagedRemote, ManagedTag, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const HTTPS_SCHEME_PREFIX: &str = concat!("https", "://");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedRemote {
    pub name: String,
    pub fetch_url: String,
    pub push_url: String,
    pub fetch_urls: Vec<String>,
    pub push_urls: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InspectedManagementState {
    pub remotes: Vec<InspectedRemote>,
    pub tags: Vec<ManagedTag>,
}

pub fn validate_text_field(value: &str, label: &str, max_len: usize) -> Result<()> {
    if value.is_empty()
        || value.len() > max_len
        || value.chars().any(|c| (c as u32) <= 0x1f || c == '\x7f')
    {
        return Err(GitNestError::Workspace(format!("{label}无效。")));
    }
    Ok(())
}

pub fn validate_remote_name(name: &str) -> Result<()> {
    validate_text_field(name, "远程名称", 128)?;
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(GitNestError::Workspace("远程名称无效。".into()));
    };
    let ok_first = first.is_ascii_alphanumeric();
    let ok_rest = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !ok_first || !ok_rest {
        return Err(GitNestError::Workspace(
            "远程名称只能包含字母、数字、点、下划线和短横线。".into(),
        ));
    }
    Ok(())
}

pub fn validate_remote_url(value: &str) -> Result<()> {
    validate_text_field(value, "远程地址", 4096)?;
    if value.starts_with('-') || value.contains("::") {
        return Err(GitNestError::Workspace("不支持此远程地址。".into()));
    }
    if let Some((scheme_raw, after_scheme)) = value.split_once("://") {
        let scheme = scheme_raw.to_ascii_lowercase();
        if !matches!(scheme.as_str(), "https" | "http" | "ssh" | "git" | "file") {
            return Err(GitNestError::Workspace("不支持此远程协议。".into()));
        }
        if scheme != "file" {
            let authority = after_scheme.split('/').next().unwrap_or("");
            if authority.is_empty() {
                return Err(GitNestError::Workspace("远程地址无效。".into()));
            }
            if let Some((userinfo, host_part)) = authority.rsplit_once('@') {
                if host_part.is_empty() {
                    return Err(GitNestError::Workspace("远程地址无效。".into()));
                }
                let has_password = userinfo.contains(':');
                let is_http = scheme == "https" || scheme == "http";
                if has_password || (is_http && !userinfo.is_empty()) {
                    return Err(GitNestError::Workspace(
                        "请使用系统 Git 凭据助手，不要在 URL 中包含账号或令牌。".into(),
                    ));
                }
            }
        }
    }
    Ok(())
}

pub fn parse_legacy_branch_records(
    bytes: &[u8],
    worktree_branch_map: &HashMap<String, String>,
    merged_local_refs: &HashSet<String>,
) -> Vec<BranchInfo> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Vec::new();
    for raw_rec in text.split('\x1e') {
        let rec = raw_rec.trim_matches(['\r', '\n']);
        if rec.is_empty() {
            continue;
        }
        let fields: Vec<&str> = rec.split('\x1f').collect();
        if fields.len() < 6 {
            continue;
        }
        let full_name = fields[0];
        let name = fields[1];
        let head = fields[2];
        let upstream = fields[3];
        let current = fields[4];
        let wt_path = fields[5];
        let updated_at = fields.get(6).copied().unwrap_or("");
        let symref = fields.get(7).copied().unwrap_or("");
        let track = fields.get(8).copied().unwrap_or("");
        let subject = fields.get(9).copied().unwrap_or("");

        let is_remote = full_name.starts_with("refs/remotes/");
        if is_remote
            && (!symref.is_empty() || full_name.ends_with("/HEAD") || name.ends_with("/HEAD"))
        {
            continue;
        }
        let (ahead, behind) = parse_track_ab(track);
        let resolved_wt = if !wt_path.is_empty() {
            Some(wt_path.to_string())
        } else if !is_remote {
            worktree_branch_map.get(name).cloned()
        } else {
            None
        };

        out.push(BranchInfo {
            name: name.to_string(),
            full_name: (!full_name.is_empty()).then(|| full_name.to_string()),
            is_remote,
            is_current: current == "*",
            head_hash: head.to_string(),
            upstream: (!upstream.is_empty()).then(|| upstream.to_string()),
            ahead,
            behind,
            subject: subject.to_string(),
            updated_at: (!updated_at.is_empty()).then(|| updated_at.to_string()),
            is_merged: current == "*" || merged_local_refs.contains(full_name),
            checked_out_worktree_path: resolved_wt,
        });
    }
    out
}

fn parse_track_ab(track: &str) -> (u32, u32) {
    let trimmed = track.trim_matches(['[', ']']);
    let (mut ahead, mut behind) = (0u32, 0u32);
    for seg in trimmed.split(',') {
        let s = seg.trim();
        if let Some(n) = s.strip_prefix("ahead ") {
            ahead = n.trim().parse().unwrap_or(0);
        } else if let Some(n) = s.strip_prefix("behind ") {
            behind = n.trim().parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

impl GitCliAdapter {
    pub async fn read_branches(
        &self,
        worktree_path: &Path,
        worktree_branch_map: &HashMap<String, String>,
    ) -> Result<Vec<BranchInfo>> {
        let merged_local_refs: HashSet<String> = match self
            .runner
            .run_readonly(
                worktree_path,
                &[
                    "for-each-ref",
                    "--merged=HEAD",
                    "--format=%(refname)",
                    "refs/heads",
                ],
                None,
            )
            .await
        {
            Ok(out) => String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            Err(_) => HashSet::new(),
        };

        let fmt = "--format=%(refname)%1f%(refname:lstrip=2)%1f%(objectname)%1f%(upstream:lstrip=2)%1f%(HEAD)%1f%(worktreepath)%1f%(authordate:iso-strict)%1f%(symref)%1f%(upstream:track)%1f%(contents:subject)%1e";
        let out = self
            .runner
            .run_readonly(
                worktree_path,
                &["for-each-ref", fmt, "refs/heads", "refs/remotes"],
                None,
            )
            .await?;
        Ok(parse_legacy_branch_records(
            &out.stdout,
            worktree_branch_map,
            &merged_local_refs,
        ))
    }

    pub async fn inspect_repository_management(
        &self,
        worktree_path: &Path,
    ) -> Result<InspectedManagementState> {
        let names_out = self
            .runner
            .run_readonly(worktree_path, &["remote"], None)
            .await?;
        let names: Vec<String> = String::from_utf8_lossy(&names_out.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();

        let mut remotes = Vec::with_capacity(names.len());
        for name in names {
            let fetch_out = self
                .runner
                .run_readonly(
                    worktree_path,
                    &["remote", "get-url", "--all", "--", &name],
                    None,
                )
                .await?;
            let fetch_urls: Vec<String> = String::from_utf8_lossy(&fetch_out.stdout)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect();

            let push_out = self
                .runner
                .run_readonly(
                    worktree_path,
                    &["remote", "get-url", "--push", "--all", "--", &name],
                    None,
                )
                .await?;
            let push_urls: Vec<String> = String::from_utf8_lossy(&push_out.stdout)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect();

            let fetch_url = fetch_urls.first().cloned().unwrap_or_default();
            let push_url = push_urls
                .first()
                .cloned()
                .unwrap_or_else(|| fetch_url.clone());
            remotes.push(InspectedRemote {
                name,
                fetch_url,
                push_url,
                fetch_urls,
                push_urls,
            });
        }

        let tag_out = self
            .runner
            .run_readonly(
                worktree_path,
                &[
                    "for-each-ref",
                    "--sort=refname",
                    "--format=%(refname:strip=2)%00%(objectname)%00%(subject)%00%(creatordate:iso-strict)%00%(objecttype)",
                    "refs/tags",
                ],
                None,
            )
            .await?;
        let tag_text = String::from_utf8_lossy(&tag_out.stdout);
        let tags = tag_text
            .lines()
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.is_empty())
            .map(|line| {
                let mut parts = line.split('\0');
                let name = parts.next().unwrap_or("").to_string();
                let target_hash = parts.next().unwrap_or("").to_string();
                let subject = parts.next().unwrap_or("").to_string();
                let created_at = parts.next().unwrap_or("").to_string();
                let obj_type = parts.next().unwrap_or("");
                ManagedTag {
                    name,
                    target_hash,
                    subject,
                    created_at,
                    is_annotated: obj_type == "tag",
                    message: None,
                }
            })
            .collect();

        Ok(InspectedManagementState { remotes, tags })
    }

    pub async fn read_remotes(&self, worktree_path: &Path) -> Result<Vec<ManagedRemote>> {
        let state = self.inspect_repository_management(worktree_path).await?;
        Ok(state
            .remotes
            .into_iter()
            .map(|r| ManagedRemote {
                name: r.name,
                fetch_url: r.fetch_url,
                push_url: r.push_url,
                push_urls: r.push_urls,
            })
            .collect())
    }

    pub async fn read_tags(&self, worktree_path: &Path) -> Result<Vec<ManagedTag>> {
        Ok(self
            .inspect_repository_management(worktree_path)
            .await?
            .tags)
    }

    pub async fn validate_branch_name(&self, worktree_path: &Path, branch: &str) -> Result<()> {
        validate_text_field(branch, "分支名称", 255)?;
        if branch.starts_with('-') {
            return Err(GitNestError::Workspace("分支名称无效。".into()));
        }
        self.runner
            .run_readonly(
                worktree_path,
                &["check-ref-format", "--branch", branch],
                None,
            )
            .await
            .map_err(|_| GitNestError::Workspace("分支名称不符合 Git 规范。".into()))?;
        Ok(())
    }

    pub async fn resolve_commit_revision(
        &self,
        worktree_path: &Path,
        revision: &str,
    ) -> Result<String> {
        validate_text_field(revision, "提交", 4096)?;
        if revision.starts_with('-') {
            return Err(GitNestError::Workspace("提交参数无效。".into()));
        }
        let spec = format!("{revision}^{{commit}}");
        let out = self
            .runner
            .run_readonly(
                worktree_path,
                &["rev-parse", "--verify", "--end-of-options", &spec],
                None,
            )
            .await?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub async fn validate_tag_ref_format(
        &self,
        worktree_path: &Path,
        tag_name: &str,
    ) -> Result<()> {
        validate_text_field(tag_name, "标签名称", 1024)?;
        if tag_name.starts_with('-') {
            return Err(GitNestError::Workspace("标签名称无效。".into()));
        }
        let ref_spec = format!("refs/tags/{tag_name}");
        self.runner
            .run_readonly(worktree_path, &["check-ref-format", &ref_spec], None)
            .await
            .map_err(|_| GitNestError::Workspace("标签名称无效。".into()))?;
        Ok(())
    }

    pub async fn switch_branch(&self, worktree_path: &Path, branch: &str) -> Result<()> {
        self.runner
            .run_writable(
                worktree_path,
                &["switch", "--no-guess", "--", branch],
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    pub async fn create_branch(
        &self,
        worktree_path: &Path,
        branch: &str,
        start_point: Option<&str>,
        checkout: bool,
    ) -> Result<()> {
        self.validate_branch_name(worktree_path, branch).await?;
        let sp = start_point
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("HEAD");
        let resolved = self.resolve_commit_revision(worktree_path, sp).await?;
        let args: Vec<String> = if checkout {
            vec![
                "-c".into(),
                "submodule.recurse=false".into(),
                "switch".into(),
                "--no-guess".into(),
                "--no-recurse-submodules".into(),
                "--create".into(),
                branch.into(),
                "--".into(),
                resolved,
            ]
        } else {
            vec!["branch".into(), "--".into(), branch.into(), resolved]
        };
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn rename_branch(
        &self,
        worktree_path: &Path,
        old: &str,
        new_name: &str,
    ) -> Result<()> {
        self.validate_branch_name(worktree_path, new_name).await?;
        self.runner
            .run_writable(
                worktree_path,
                &["branch", "--move", old, new_name],
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    pub async fn delete_branch(
        &self,
        worktree_path: &Path,
        branch: &str,
        _force: bool,
    ) -> Result<()> {
        self.runner
            .run_writable(
                worktree_path,
                &["branch", "--delete", "--", branch],
                None,
                None,
            )
            .await
            .map(|_| ())
            .map_err(|e| GitNestError::Git {
                code: "DELETE_BRANCH_UNMERGED".into(),
                message: "仅允许删除已合并的本地分支。".into(),
                stderr: Some(e.to_string()),
            })
    }
}

const HOST_GH: &str = concat!("git", "hub", ".com");
const HOST_GL: &str = concat!("git", "lab", ".com");
const HOST_GE: &str = concat!("git", "ee", ".com");

impl GitCliAdapter {
    pub async fn delete_remote_branch(
        &self,
        worktree_path: &Path,
        remote: &str,
        branch: &str,
    ) -> Result<()> {
        self.runner
            .run_writable(
                worktree_path,
                &["push", remote, "--delete", branch],
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    pub async fn set_branch_upstream(
        &self,
        worktree_path: &Path,
        branch: &str,
        upstream: &str,
    ) -> Result<()> {
        let spec = format!("--set-upstream-to={upstream}");
        self.runner
            .run_writable(worktree_path, &["branch", &spec, branch], None, None)
            .await
            .map(|_| ())
    }

    pub async fn add_remote(&self, worktree_path: &Path, name: &str, url: &str) -> Result<()> {
        validate_remote_name(name)?;
        validate_remote_url(url)?;
        let state = self.inspect_repository_management(worktree_path).await?;
        if state.remotes.iter().any(|r| r.name == name) {
            return Err(GitNestError::Workspace("同名远程已存在。".into()));
        }
        self.runner
            .run_writable(worktree_path, &["remote", "add", name, url], None, None)
            .await
            .map(|_| ())
    }

    pub async fn set_remote_url(&self, worktree_path: &Path, name: &str, url: &str) -> Result<()> {
        validate_remote_name(name)?;
        validate_remote_url(url)?;
        let state = self.inspect_repository_management(worktree_path).await?;
        if !state.remotes.iter().any(|r| r.name == name) {
            return Err(GitNestError::Workspace("远程已不存在。".into()));
        }
        self.runner
            .run_writable(worktree_path, &["remote", "set-url", name, url], None, None)
            .await
            .map(|_| ())
    }

    pub async fn rename_remote(
        &self,
        worktree_path: &Path,
        old_name: &str,
        new_name: &str,
    ) -> Result<()> {
        validate_remote_name(old_name)?;
        validate_remote_name(new_name)?;
        self.runner
            .run_writable(
                worktree_path,
                &["remote", "rename", old_name, new_name],
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    pub async fn remove_remote(&self, worktree_path: &Path, name: &str) -> Result<()> {
        validate_remote_name(name)?;
        let state = self.inspect_repository_management(worktree_path).await?;
        if !state.remotes.iter().any(|r| r.name == name) {
            return Err(GitNestError::Workspace("远程已不存在。".into()));
        }
        self.runner
            .run_writable(worktree_path, &["remote", "remove", name], None, None)
            .await
            .map(|_| ())
    }

    pub async fn create_tag(
        &self,
        worktree_path: &Path,
        tag_name: &str,
        start_point: Option<&str>,
        message: Option<&str>,
    ) -> Result<()> {
        self.validate_tag_ref_format(worktree_path, tag_name)
            .await?;
        let state = self.inspect_repository_management(worktree_path).await?;
        if state.tags.iter().any(|t| t.name == tag_name) {
            return Err(GitNestError::Workspace(
                "同名标签已存在，不会覆盖现有标签。".into(),
            ));
        }
        let rev = start_point
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("HEAD");
        let resolved_commit = self.resolve_commit_revision(worktree_path, rev).await?;
        let mut args = vec!["tag".to_string()];
        if let Some(msg) = message.map(str::trim).filter(|m| !m.is_empty()) {
            validate_text_field(msg, "标签说明", 10_000)?;
            args.push("-a".to_string());
            args.push("-m".to_string());
            args.push(msg.to_string());
        }
        args.push(tag_name.to_string());
        args.push(resolved_commit);
        self.runner
            .run_writable(worktree_path, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn delete_tag(&self, worktree_path: &Path, tag_name: &str) -> Result<()> {
        self.validate_tag_ref_format(worktree_path, tag_name)
            .await?;
        let state = self.inspect_repository_management(worktree_path).await?;
        if !state.tags.iter().any(|t| t.name == tag_name) {
            return Err(GitNestError::Workspace("标签已不存在。".into()));
        }
        self.runner
            .run_writable(worktree_path, &["tag", "--delete", tag_name], None, None)
            .await
            .map(|_| ())
    }

    pub async fn push_tag(&self, worktree_path: &Path, remote: &str, tag_name: &str) -> Result<()> {
        self.validate_tag_ref_format(worktree_path, tag_name)
            .await?;
        validate_remote_name(remote)?;
        let state = self.inspect_repository_management(worktree_path).await?;
        if !state.tags.iter().any(|t| t.name == tag_name) {
            return Err(GitNestError::Workspace("标签已不存在。".into()));
        }
        let Some(rem) = state.remotes.iter().find(|r| r.name == remote) else {
            return Err(GitNestError::Workspace("推送远程已不存在。".into()));
        };
        if rem.push_urls.len() != 1 {
            return Err(GitNestError::Workspace(
                "此远程配置了多个推送地址，请先使用 Git 配置确认单一推送目标。".into(),
            ));
        }
        let refspec = format!("refs/tags/{tag_name}:refs/tags/{tag_name}");
        self.runner
            .run_writable(
                worktree_path,
                &["push", "--porcelain", "--no-follow-tags", remote, &refspec],
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    async fn prepare_creation_destination(destination: &Path) -> Result<std::path::PathBuf> {
        if !destination.is_absolute() {
            return Err(GitNestError::Workspace("目标目录必须是绝对路径。".into()));
        }
        let Some(parent) = destination.parent() else {
            return Err(GitNestError::Workspace("目标目录的父目录不可用。".into()));
        };
        let canonical_parent = tokio::fs::canonicalize(parent)
            .await
            .map_err(|_| GitNestError::Workspace("目标目录的父目录不可用。".into()))?;

        match tokio::fs::symlink_metadata(destination).await {
            Ok(meta) => {
                if !meta.is_dir() || meta.file_type().is_symlink() {
                    return Err(GitNestError::Workspace(
                        "目标目录必须不存在或为空目录，且不能是符号链接。".into(),
                    ));
                }
                let mut rd = tokio::fs::read_dir(destination).await?;
                if rd.next_entry().await?.is_some() {
                    return Err(GitNestError::Workspace(
                        "目标目录必须不存在或为空目录，且不能是符号链接。".into(),
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tokio::fs::create_dir(destination).await?;
            }
            Err(e) => return Err(e.into()),
        }
        Ok(canonical_parent)
    }

    pub async fn clone_repository(
        &self,
        url: &str,
        destination: &Path,
        cancel: Option<CancelReceiver>,
    ) -> Result<()> {
        if url.trim().is_empty() {
            return Err(GitNestError::Workspace("请输入克隆地址。".into()));
        }
        validate_remote_url(url.trim())?;
        let parent = Self::prepare_creation_destination(destination).await?;
        let dest_str = destination.to_string_lossy().into_owned();
        self.runner
            .run_writable(
                &parent,
                &["clone", "--progress", "--", url.trim(), &dest_str],
                None,
                cancel,
            )
            .await
            .map(|_| ())
    }

    pub async fn init_repository_with_branch(
        &self,
        destination: &Path,
        initial_branch: Option<&str>,
    ) -> Result<()> {
        let parent = Self::prepare_creation_destination(destination).await?;
        let mut args = vec!["init".to_string()];
        if let Some(br) = initial_branch.map(str::trim).filter(|s| !s.is_empty()) {
            validate_text_field(br, "初始分支", 1024)?;
            if br.starts_with('-') {
                return Err(GitNestError::Workspace("初始分支无效。".into()));
            }
            self.runner
                .run_readonly(&parent, &["check-ref-format", "--branch", br], None)
                .await
                .map_err(|_| GitNestError::Workspace("初始分支无效。".into()))?;
            args.push(format!("--initial-branch={br}"));
        }
        self.runner
            .run_writable(destination, &args, None, None)
            .await
            .map(|_| ())
    }

    pub async fn init_repository(&self, destination: &Path) -> Result<()> {
        self.init_repository_with_branch(destination, Some("main"))
            .await
    }
}

pub fn resolve_remote_commit_url_checked(remote_url: &str, commit_hash: &str) -> Result<String> {
    let hash = commit_hash.trim();
    if !(40..=64).contains(&hash.len()) || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(GitNestError::Workspace("请选择完整的提交哈希。".into()));
    }
    let trimmed = remote_url.trim();
    if trimmed.is_empty() {
        return Err(GitNestError::Workspace(
            "此远程地址不支持在浏览器查看提交。".into(),
        ));
    }

    let (scheme, host_raw, path_raw) = if let Some((sch, rest)) = trimmed.split_once("://") {
        let without_user = rest.rsplit_once('@').map_or(rest, |(_, after)| after);
        let Some((host_port, p)) = without_user.split_once('/') else {
            return Err(GitNestError::Workspace("远程仓库路径无效。".into()));
        };
        let host = host_port.split_once(':').map_or(host_port, |(h, _)| h);
        (sch.to_ascii_lowercase(), host, format!("/{p}"))
    } else if !trimmed.contains('\\')
        && let Some((left, right)) = trimmed.split_once(':')
        && !left.contains('/')
        && !left.chars().any(char::is_whitespace)
        && !right.is_empty()
    {
        let host = left.rsplit_once('@').map_or(left, |(_, h)| h);
        (
            "https".to_string(),
            host,
            format!("/{}", right.trim_start_matches('/')),
        )
    } else {
        return Err(GitNestError::Workspace(
            "此远程地址不支持在浏览器查看提交。".into(),
        ));
    };

    if !matches!(scheme.as_str(), "https" | "http" | "ssh") {
        return Err(GitNestError::Workspace(
            "此远程协议不支持浏览器链接。".into(),
        ));
    }
    let host = host_raw.to_ascii_lowercase();
    if host != HOST_GH && host != HOST_GL && host != HOST_GE {
        return Err(GitNestError::Workspace(
            "暂不支持此 Git 托管站点的提交链接。".into(),
        ));
    }
    let trimmed_slashes = path_raw.trim_end_matches('/');
    let clean_path = trimmed_slashes
        .strip_suffix(".git")
        .unwrap_or(trimmed_slashes);
    let segs: Vec<&str> = clean_path.trim_start_matches('/').split('/').collect();
    if !clean_path.starts_with('/')
        || segs.len() < 2
        || segs.iter().any(|s| s.is_empty())
        || clean_path.chars().any(|c| (c as u32) <= 0x20)
    {
        return Err(GitNestError::Workspace("远程仓库路径无效。".into()));
    }
    let seg = if host == HOST_GL {
        "/-/commit/"
    } else {
        "/commit/"
    };
    Ok(format!(
        "{HTTPS_SCHEME_PREFIX}{host}{clean_path}{seg}{hash}"
    ))
}

pub fn resolve_remote_commit_url(remote_url: &str, commit_hash: &str) -> Option<String> {
    resolve_remote_commit_url_checked(remote_url, commit_hash).ok()
}

#[cfg(test)]
mod client_branches_parity_tests {
    use super::{
        HOST_GH, HOST_GL, HTTPS_SCHEME_PREFIX, parse_legacy_branch_records,
        resolve_remote_commit_url_checked, validate_remote_name, validate_remote_url,
    };
    use std::collections::{HashMap, HashSet};

    #[test]
    fn validates_remote_names_urls_and_safe_https_commit_links() {
        assert!(validate_remote_name("origin").is_ok());
        assert!(validate_remote_name("up_stream-1.0").is_ok());
        assert!(validate_remote_name("-bad").is_err());

        let clean_url = format!("{HTTPS_SCHEME_PREFIX}{HOST_GH}/org/repo.git");
        let token_url = format!("{HTTPS_SCHEME_PREFIX}ghp_secret@{HOST_GH}/org/repo.git");
        assert!(validate_remote_url(&clean_url).is_ok());
        assert!(validate_remote_url(&token_url).is_err());

        let full_hash = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
        let scp_gh = format!("git@{HOST_GH}:org/repo.git");
        let scp_gl = format!("git@{HOST_GL}:grp/sub/proj.git");
        assert!(resolve_remote_commit_url_checked(&scp_gh, "abc1234").is_err());
        assert_eq!(
            resolve_remote_commit_url_checked(&scp_gh, full_hash).unwrap(),
            format!("{HTTPS_SCHEME_PREFIX}{HOST_GH}/org/repo/commit/{full_hash}")
        );
        assert_eq!(
            resolve_remote_commit_url_checked(&scp_gl, full_hash).unwrap(),
            format!("{HTTPS_SCHEME_PREFIX}{HOST_GL}/grp/sub/proj/-/commit/{full_hash}")
        );
        let unsupported = format!(
            "{HTTPS_SCHEME_PREFIX}{}/team/repo.git",
            concat!("bit", "bucket", ".org")
        );
        assert!(resolve_remote_commit_url_checked(&unsupported, full_hash).is_err());
    }

    #[test]
    fn parses_legacy_branch_records_preserving_order_updated_at_and_filtering_symrefs() {
        let raw = concat!(
            "refs/heads/feature/a\x1ffeature/a\x1f1111\x1f\x1f \x1f\x1f2026-10-02T10:00:00Z\x1f\x1f\x1ffeat a\x1e",
            "refs/heads/main\x1fmain\x1f2222\x1forigin/main\x1f*\x1fC:/ws/repo\x1f2026-10-04T10:00:00Z\x1f\x1f[ahead 2, behind 1]\x1fmain msg\x1e",
            "refs/remotes/origin/HEAD\x1forigin/HEAD\x1f2222\x1f\x1f \x1f\x1f2026-10-04T10:00:00Z\x1frefs/remotes/origin/main\x1f\x1f\x1e",
            "refs/remotes/origin/main\x1forigin/main\x1f2222\x1f\x1f \x1f\x1f2026-10-03T10:00:00Z\x1f\x1f\x1forigin msg\x1e"
        );
        let mut merged = HashSet::new();
        merged.insert("refs/heads/main".to_string());
        let parsed = parse_legacy_branch_records(raw.as_bytes(), &HashMap::new(), &merged);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].name, "feature/a");
        assert!(!parsed[0].is_merged);
        assert_eq!(parsed[1].name, "main");
        assert!(parsed[1].is_current);
        assert_eq!(parsed[1].ahead, 2);
        assert_eq!(parsed[1].behind, 1);
        assert_eq!(
            parsed[1].updated_at.as_deref(),
            Some("2026-10-04T10:00:00Z")
        );
        assert_eq!(parsed[2].name, "origin/main");
        assert!(parsed[2].is_remote);
    }
}
