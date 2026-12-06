use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const PIPELINE_FILTER: &str = "if . == null then null else {id,status,ref,sha,source,web_url,created_at,updated_at,started_at,finished_at,duration} end";
const JOBS_FILTER: &str = "[.[] | {id,name,stage,status,allow_failure,duration,failure_reason,web_url,created_at,started_at,finished_at}]";

#[derive(Clone, Debug)]
pub struct Pipeline {
    pub id: u64,
    pub status: String,
    pub sha: String,
    pub web_url: String,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub id: u64,
    pub name: String,
    pub stage: String,
    pub status: String,
}

pub struct Client {
    pub host: String,
    pub project: String,
    base: String,
    id: String,
    token: String,
}

impl Client {
    pub fn from_repo(repo: &Path) -> Result<Self, String> {
        let remote = remote_url(repo)
            .ok_or_else(|| "no git remote; GitLab project is unknown".to_string())?;
        let (scheme, host, project) =
            parse_remote(&remote).ok_or_else(|| format!("cannot parse GitLab remote: {remote}"))?;
        let base = std::env::var("GITLAB_URL")
            .unwrap_or_else(|_| format!("{scheme}://{host}"))
            .trim_end_matches('/')
            .to_string();
        let token = std::env::var("GITLAB_TOKEN")
            .map_err(|_| "GITLAB_TOKEN is not set (needs read_api scope)".to_string())?;
        Ok(Self {
            base,
            host,
            id: percent_encode(&project),
            project,
            token,
        })
    }

    pub fn latest_pipeline(&self, branch: &str) -> Result<(String, Option<u64>), String> {
        let body = self.get(&format!(
            "/pipelines?ref={}&per_page=1",
            percent_encode(branch)
        ))?;
        normalize_pipeline(&body, true)
    }

    pub fn pipeline(&self, id: &str) -> Result<(String, Option<u64>), String> {
        let body = self.get(&format!("/pipelines/{}", percent_encode(id)))?;
        normalize_pipeline(&body, false)
    }

    pub fn job_list(&self, pipeline_id: u64) -> Result<Vec<Job>, String> {
        let body = self.get(&format!("/pipelines/{pipeline_id}/jobs?per_page=100"))?;
        let output = jq(
            &body,
            ".[] | [.id, .name, .stage, .status] | @tsv",
            true,
            &[],
        )?;
        let mut jobs = Vec::new();
        for line in output.lines() {
            let mut fields = line.splitn(4, '\t');
            let Some(id) = fields.next().and_then(|id| id.parse().ok()) else {
                continue;
            };
            let Some(name) = fields.next() else { continue };
            let Some(stage) = fields.next() else { continue };
            let Some(status) = fields.next() else {
                continue;
            };
            jobs.push(Job {
                id,
                name: name.to_string(),
                stage: stage.to_string(),
                status: status.to_string(),
            });
        }
        Ok(jobs)
    }

    pub fn jobs(&self, pipeline_id: u64) -> Result<String, String> {
        let body = self.get(&format!("/pipelines/{pipeline_id}/jobs?per_page=100"))?;
        jq(&body, JOBS_FILTER, false, &[])
    }

    pub fn resolve_job(&self, job: &str, pipeline_id: Option<u64>) -> Result<u64, String> {
        if let Ok(id) = job.parse::<u64>() {
            return Ok(id);
        }
        let id = pipeline_id
            .ok_or_else(|| "no pipeline for this branch; pass --pipeline".to_string())?;
        let body = self.get(&format!("/pipelines/{id}/jobs?per_page=100"))?;
        let found = jq(
            &body,
            "map(select(.name == $name)) | first | .id // empty",
            true,
            &[("name", job)],
        )?;
        found
            .trim()
            .parse()
            .map_err(|_| format!("no job named {job:?} in pipeline {id}"))
    }

    pub fn job_status(&self, job_id: u64) -> Result<String, String> {
        let body = self.get(&format!("/jobs/{job_id}"))?;
        jq(&body, ".status // empty", true, &[])
    }

    pub fn trace(&self, job_id: u64) -> Result<Vec<u8>, String> {
        self.get(&format!("/jobs/{job_id}/trace"))
    }

    /// Pipelines for recent commits, newest first.
    pub fn recent_pipelines(&self, limit: usize) -> Result<Vec<Pipeline>, String> {
        let body = self.get(&format!("/pipelines?per_page={limit}"))?;
        let output = jq(
            &body,
            ".[] | [.id, .status, .sha, (.web_url // \"\")] | @tsv",
            true,
            &[],
        )?;
        let mut pipelines = Vec::new();
        for line in output.lines() {
            let mut fields = line.splitn(4, '\t');
            let Some(id) = fields.next().and_then(|id| id.parse().ok()) else {
                continue;
            };
            let Some(status) = fields.next() else {
                continue;
            };
            let Some(sha) = fields.next() else { continue };
            let web_url = fields.next().unwrap_or("").to_string();
            pipelines.push(Pipeline {
                id,
                status: status.to_string(),
                sha: sha.to_string(),
                web_url,
            });
        }
        Ok(pipelines)
    }

    fn get(&self, path: &str) -> Result<Vec<u8>, String> {
        let url = format!("{}/api/v4/projects/{}{}", self.base, self.id, path);
        curl_get(&url, &self.token)
    }
}

fn normalize_pipeline(body: &[u8], list: bool) -> Result<(String, Option<u64>), String> {
    let first = if list {
        jq(body, "if length == 0 then null else .[0] end", false, &[])?.into_bytes()
    } else {
        body.to_vec()
    };
    let pipeline = jq(&first, PIPELINE_FILTER, false, &[])?;
    let id = jq(pipeline.as_bytes(), ".id // empty", true, &[])?;
    let id = if id.is_empty() {
        None
    } else {
        Some(
            id.trim()
                .parse()
                .map_err(|_| format!("unexpected pipeline id: {id}"))?,
        )
    };
    Ok((pipeline, id))
}

fn remote_url(repo: &Path) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()?;
    if output.status.success() {
        let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !url.is_empty() {
            return Some(url);
        }
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .arg("remote")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    for name in String::from_utf8_lossy(&output.stdout).lines() {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let output = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["remote", "get-url", name])
            .output()
            .ok()?;
        if output.status.success() {
            let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !url.is_empty() {
                return Some(url);
            }
        }
    }
    None
}

fn parse_remote(url: &str) -> Option<(String, String, String)> {
    let url = url.trim();
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) => (scheme.to_string(), rest),
        None => ("https".to_string(), url),
    };
    let rest = rest.rsplit_once('@').map_or(rest, |(_, rest)| rest);
    let (host, path) = if url.contains("://") {
        rest.split_once('/')?
    } else {
        rest.split_once(':')?
    };
    let host = host.trim();
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    if host.is_empty() || path.is_empty() {
        return None;
    }
    let scheme = if scheme == "http" { "http" } else { "https" };
    Some((scheme.to_string(), host.to_string(), path.to_string()))
}

fn curl_get(url: &str, token: &str) -> Result<Vec<u8>, String> {
    let config = format!(
        "url = \"{}\"\nheader = \"PRIVATE-TOKEN: {}\"\nsilent\nshow-error\nfail-with-body\ncompressed\nconnect-timeout = 5\nmax-time = 30\n",
        config_escape(url),
        config_escape(token)
    );
    let mut child = Command::new("curl")
        .arg("--config")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("curl: {error}"))?;
    child
        .stdin
        .take()
        .expect("curl stdin")
        .write_all(config.as_bytes())
        .map_err(|error| format!("curl stdin: {error}"))?;
    let output = child
        .wait_with_output()
        .map_err(|error| format!("curl: {error}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let body = String::from_utf8_lossy(&output.stdout);
    let error = String::from_utf8_lossy(&output.stderr);
    let detail = if body.trim().is_empty() {
        error.trim().to_string()
    } else {
        body.trim().to_string()
    };
    let detail = detail.chars().take(800).collect::<String>();
    Err(format!("GitLab request failed: {detail}"))
}

fn jq(body: &[u8], filter: &str, raw: bool, args: &[(&str, &str)]) -> Result<String, String> {
    let mut command = Command::new("jq");
    command.arg(if raw { "-r" } else { "-c" });
    for (key, value) in args {
        command.args(["--arg", key, value]);
    }
    command.arg(filter);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("jq: {error}"))?;
    child
        .stdin
        .take()
        .expect("jq stdin")
        .write_all(body)
        .map_err(|error| format!("jq stdin: {error}"))?;
    let output = child
        .wait_with_output()
        .map_err(|error| format!("jq: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(format!(
            "jq: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn config_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
