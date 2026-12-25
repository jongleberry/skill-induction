use crate::attribution::{Attribution, checkout_repository, remote_name};
use crate::dataflow::{self, Access, Producer, Resource};
use crate::model::{Evidence, Kind, Location, Pattern, Session};
use crate::similar::{self, Signature};
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

static EXIT: LazyLock<Regex> = LazyLock::new(|| {
    // Claude Code puts a bare "Exit code N" only on the first line; later lines are command output.
    Regex::new(
        r"(?im)^(?:process exited with code|exit(?:[_ ]code)?\s*:)\s*(-?\d+)|\Aexit code\s+(-?\d+)",
    )
    .unwrap()
});
static MISSING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^(?:(?:[^\n]{0,100}: )?command not found: |[^\n]{1,120}: (?:command not found|not found)$)").unwrap()
});
static BAD_ARGS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^(?:[^\n]{0,80}: )?(?:error: )?(?:unknown (?:flag|option|subcommand|argument)|unrecognized (?:flag|option|argument)|unexpected argument|invalid (?:argument|parameter|option|params)|missing required (?:argument|parameter))\b").unwrap()
});
static MISSING_INPUT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^(?:[^\n]{0,100}: )?(?:file does not exist|no such file or directory|file not found)\b").unwrap()
});
static SANDBOX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^(?:[^\n]{0,140}: )?(?:sandbox(?: restriction| denied| prevents| violation)|permission denied|operation not permitted|read-only file system|exec command rejected|approval (?:denied|required|rejected)|host key verification failed)\b").unwrap()
});

/// Whether a call's own arguments ask to leave the sandbox: Codex's field, then Antigravity's and
/// Claude Code's.
pub fn escalated(args: &Value) -> bool {
    args["sandbox_permissions"] == "require_escalated"
        || args["BypassSandbox"] == true
        || args["dangerouslyDisableSandbox"] == true
}

// A code-mode script asks to run a command outside the sandbox through the call's options.
static ESCALATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"sandbox_permissions\s*:\s*["'`]require_escalated["'`]"#).unwrap()
});
// A `cmd` option whose whole value is a string literal; a template with `${` is not one.
static LITERAL_CMD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"\bcmd\s*:\s*(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`((?:[^`\\$]|\\.)*)`)\s*[,}]"#,
    )
    .unwrap()
});

// A `cmd` option that is a template with values filled in at run time, such as `git -C ${dir} push`.
static TEMPLATE_CMD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bcmd\s*:\s*`((?:[^`\\]|\\.)*)`").unwrap());

/// A code-mode script's request to run a command outside the sandbox.
#[derive(Clone, Default)]
pub struct EscalationRequest {
    /// The command, when its call names it as a literal.
    command: Option<String>,
    /// What the command does. None when a helper or a variable supplies the whole command.
    pub label: Option<String>,
}

fn command_label(command: &str) -> String {
    operation("exec_command", &serde_json::json!({ "cmd": command })).0
}

pub fn escalation_requests(script: &str) -> Vec<EscalationRequest> {
    let starts: Vec<usize> = script
        .match_indices("exec_command")
        .map(|(start, _)| start)
        .collect();
    let mut requests = vec![
        EscalationRequest::default();
        ESCALATION
            .find_iter(&script[..starts.first().copied().unwrap_or(script.len())])
            .count()
    ];
    for (n, &start) in starts.iter().enumerate() {
        let call = &script[start..starts.get(n + 1).copied().unwrap_or(script.len())];
        let count = ESCALATION.find_iter(call).count();
        let literal = LITERAL_CMD.captures(call).and_then(|captures| {
            let raw = (1..=3).find_map(|group| captures.get(group))?.as_str();
            Some(unescape(raw).trim().to_owned())
        });
        match (count, literal) {
            (1, Some(command)) => requests.push(EscalationRequest {
                label: Some(command_label(&command)),
                command: Some(command),
            }),
            _ => {
                let label = TEMPLATE_CMD
                    .captures(call)
                    .map(|captures| command_label(&unescape(&captures[1])))
                    .filter(|label| label != "shell");
                let request = EscalationRequest {
                    command: None,
                    label,
                };
                requests.extend(std::iter::repeat_n(request, count));
            }
        }
    }
    requests
}

fn unescape(literal: &str) -> String {
    let mut text = String::with_capacity(literal.len());
    let mut chars = literal.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some('r') => text.push('\r'),
            Some(other) => text.push(other),
            None => {}
        }
    }
    text
}

// A code-mode script that is still running names the cell a later `wait` call polls.
static RUNNING_CELL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\AScript running with cell ID (\S+)").unwrap());

// A tool a code-mode script calls, such as `tools.write_stdin(` or `tools.apply_patch(`.
static SCRIPT_TOOL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\btools\.(\w+)\s*\(").unwrap());

// A code-mode script that calls one kind of tool, and runs no shell command, does what that tool
// does, so it gets the label a direct call of the tool gets.
fn script_tool(script: &str) -> Option<&str> {
    let mut tools = SCRIPT_TOOL
        .captures_iter(script)
        .map(|captures| captures.get(1).unwrap().as_str());
    let first = tools.next()?;
    (first != "exec_command" && tools.all(|tool| tool == first)).then_some(first)
}

// Row times have millisecond precision, so a start this close to an earlier end is not an overlap.
const OVERLAP_SLACK_SECONDS: f64 = 0.002;

// Messages a harness shows when it stops a turn for quota or sign-in, not for anything the agent did.
static HARNESS_STOP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:hit your [\w-]+ limit|usage limit|rate limit|quota (?:exceeded|exhausted)|credit balance is too low|login expired|please run /login|not logged in)\b").unwrap()
});

#[derive(PartialEq)]
enum Outcome {
    Pending,
    Success,
    Ignored,
    Failure(Kind),
}

// A terminal session can outlive the turn that launched it.
struct ShellOrigin {
    output: String,
    remaining: usize,
    interrupted: bool,
    command: String,
    tool: String,
    location: Location,
    context: Attribution,
}

impl ShellOrigin {
    // A poll can end mid-line, so chunks join as they are.
    fn append(&mut self, text: &str) {
        let chunk = dataflow::terminal_output(text);
        self.interrupted |= crate::classifier::INTERRUPT.is_match(chunk);
        if self.remaining == 0 || chunk.is_empty() {
            return;
        }
        for c in chunk.chars().take(self.remaining) {
            self.output.push(c);
            self.remaining -= 1;
        }
    }
}

struct Call {
    tool: String,
    operation: String,
    target: String,
    location: Location,
    context: Attribution,
    outcome: Outcome,
    escalation: bool,
    // Requests a code-mode script made to leave the sandbox that no logged command has claimed.
    escalations: Vec<EscalationRequest>,
    parallel: bool,
    nested: bool,
    wrapper: bool,
    // A `wait` call that polls a code-mode script's cell, so it is part of that script's action.
    poll: bool,
    // When a code-mode script started, in Unix seconds, when the transcript says.
    started_at: Option<f64>,
    shell: bool,
    search: bool,
    signature: Option<Signature>,
    access: Option<Access>,
    produced: Option<Resource>,
    dependency: Option<Producer>,
    elapsed_ms: Option<u64>,
    exit_code: Option<i32>,
}

impl Call {
    fn resource(&self) -> Option<&Resource> {
        self.produced
            .as_ref()
            .or_else(|| self.access.as_ref().map(|access| &access.resource))
    }

    fn read_path(&self) -> Option<&Resource> {
        self.access
            .as_ref()
            .filter(|access| access.read_only_file)
            .map(|access| &access.resource)
    }

    fn workflow_boundary(&self) -> bool {
        self.outcome != Outcome::Success
            || self.escalation
            || self.parallel
            || matches!(
                self.operation.as_str(),
                "StructuredOutput" | "update_plan" | "update_steps" | "manage_task" | "TodoWrite"
            )
    }
}

#[derive(Default)]
pub struct Analysis {
    pub session: Session,
    pub harness: Option<crate::model::Harness>,
    calls: Vec<Call>,
    pending: HashMap<String, usize>,
    in_flight: usize,
    batch_start: usize,
    // Cells that code-mode scripts in this session reported as still running.
    cells: HashSet<String>,
    // When each nested command this turn ended, in Unix seconds, and its index in `calls`.
    nested_ends: Vec<(f64, usize)>,
    producers: HashMap<Resource, Producer>,
    shells: HashMap<Resource, ShellOrigin>,
    usage: Vec<UsageRecord>,
    context: Attribution,
    cwd: String,
    usage_indices: HashMap<String, usize>,
    previous_usage: Option<(String, u64, u64)>,
    turn_started: bool,
}

struct UsageRecord {
    model: String,
    input: u64,
    cached: u64,
    location: Location,
    context: Attribution,
}

pub(crate) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value.as_bytes()[0].is_ascii_alphabetic()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte))
}

pub fn command(args: &Value) -> Option<&str> {
    [
        "cmd",
        "command",
        "CommandLine",
        "command_line",
        "commandLine",
    ]
    .into_iter()
    .find_map(|key| args[key].as_str())
}

// A non-zero exit can be a tool's status report, so keep each plain failure's code apart.
fn failure_operations(call: &Call) -> Vec<String> {
    let mut operations = vec![call.operation.clone()];
    if call.outcome == Outcome::Failure(Kind::ToolFailure)
        && let Some(code) = call.exit_code
    {
        operations.push(format!("exit {code}"));
    }
    operations
}

/// A code-reviewer run checks out its pull request under a temporary directory, but it is real work.
pub fn code_review(cwd: &str) -> bool {
    cwd.split('/')
        .any(|part| part.starts_with("code-reviewer-run-"))
}

pub fn temporary(cwd: &str) -> bool {
    [
        "/tmp/",
        "/var/tmp/",
        "/private/var/tmp/",
        "/private/tmp/",
        "/var/folders/",
        "/private/var/folders/",
    ]
    .iter()
    .any(|prefix| cwd.starts_with(prefix))
}

fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or_default()
}

pub fn shell_tool(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "bash"
            | "exec"
            | "exec_command"
            | "shell"
            | "run_terminal_command"
            | "run_command"
            | "terminal"
            | "functions.exec_command"
            | "functions__exec_command"
    )
}

pub fn operation(name: &str, args: &Value) -> (String, bool, bool) {
    let Some(command) = command(args).filter(|_| shell_tool(name)) else {
        let name = name.strip_prefix("functions.").unwrap_or(name);
        let label = if identifier(name) {
            name
        } else {
            "unknown_tool"
        };
        return (label.to_owned(), false, false);
    };
    let command = command.trim_start();
    let command = command
        .split_once(" && ")
        .filter(|(prefix, _)| prefix.starts_with("cd "))
        .map_or(command, |(_, command)| command);
    let mut words = command
        .split_whitespace()
        .skip_while(|word| word.contains('=') && !word.starts_with('-'));
    let mut executable = base_name(words.next().unwrap_or_default());
    // Label a package-runner call by the tool it runs: `pnpm exec gh` is a `gh` call.
    let mut runner = words.clone();
    let runs_tool = match executable {
        "npx" | "bunx" => true,
        "pnpm" | "npm" | "yarn" | "bun" => matches!(runner.next(), Some("exec" | "dlx" | "x")),
        "uv" => runner.next() == Some("run"),
        _ => false,
    };
    if runs_tool
        && let Some(tool) = runner.by_ref().find(|word| !word.starts_with('-'))
        && identifier(base_name(tool))
    {
        executable = base_name(tool);
        words = runner;
    }
    if !identifier(executable) {
        return ("shell".into(), true, false);
    }
    let subcommand = loop {
        match words.next() {
            Some("-C" | "--git-dir" | "--work-tree" | "--cwd" | "--dir") => {
                words.next();
            }
            Some(word) if word.starts_with('-') => {}
            word => {
                break word.filter(|word| {
                    matches!(
                        *word,
                        "status"
                            | "view"
                            | "list"
                            | "watch"
                            | "diff"
                            | "log"
                            | "show"
                            | "test"
                            | "check"
                            | "build"
                            | "run"
                            | "lint"
                            | "install"
                            | "fetch"
                            | "rev-parse"
                            | "pr"
                            | "issue"
                            | "api"
                            | "ps"
                            | "search"
                            | "event"
                            | "checkout"
                            | "branch"
                            | "rebase"
                            | "push"
                            | "worktree"
                            | "merge"
                            | "add"
                            | "commit"
                            | "stash"
                            | "restore"
                            | "switch"
                            | "remote"
                    )
                });
            }
        }
    };
    let label = match (executable, subcommand) {
        (
            "git" | "gh" | "cargo" | "pnpm" | "npm" | "docker" | "kubectl" | "pr-shepherd",
            Some(sub),
        ) => {
            let third = if matches!(sub, "pr" | "issue" | "run" | "event") {
                words.next().filter(|word| {
                    matches!(
                        *word,
                        "view" | "list" | "watch" | "status" | "checks" | "listen"
                    )
                })
            } else {
                None
            };
            third.map_or_else(
                || format!("{executable} {sub}"),
                |word| format!("{executable} {sub} {word}"),
            )
        }
        _ => executable.to_owned(),
    };
    (
        label,
        true,
        matches!(executable, "rg" | "grep" | "diff" | "cmp" | "test"),
    )
}

fn exit_code(text: &str) -> Option<i32> {
    let capture = EXIT.captures(text)?;
    capture.get(1).or(capture.get(2))?.as_str().parse().ok()
}

fn classify(text: &str, code: Option<i32>, failed: bool, shell: bool, search: bool) -> Outcome {
    if code == Some(0) && !failed {
        return Outcome::Success;
    }
    if code == Some(1)
        && search
        && !MISSING.is_match(text)
        && !BAD_ARGS.is_match(text)
        && !SANDBOX.is_match(text)
    {
        return Outcome::Ignored;
    }
    if code == Some(127) || MISSING.is_match(text) && (failed || shell) {
        return Outcome::Failure(Kind::MissingCli);
    }
    if SANDBOX.is_match(text) && (failed || shell) {
        return Outcome::Failure(Kind::Sandbox);
    }
    if BAD_ARGS.is_match(text) && (failed || shell) {
        return Outcome::Failure(Kind::BadParameters);
    }
    if (failed || shell) && MISSING_INPUT.is_match(text) {
        return Outcome::Failure(Kind::MissingInput);
    }
    if failed || code.is_some_and(|code| code != 0) {
        return Outcome::Failure(Kind::ToolFailure);
    }
    Outcome::Success
}

impl Analysis {
    pub fn identify(&mut self, model: &str, cwd: &str, remote: &str) {
        self.context.set_model(model);
        if !cwd.is_empty() && cwd != self.cwd {
            self.cwd = cwd.to_owned();
            self.session.temporary |= temporary(cwd);
            self.session.code_review |= code_review(cwd);
            self.context.repository =
                remote_name(remote).or_else(|| checkout_repository(Path::new(cwd)));
        } else if let Some(repository) = remote_name(remote) {
            self.context.repository = Some(repository);
        }
    }

    pub fn user(&mut self) {
        self.flush();
        self.turn_started = true;
        self.session.turns += 1;
    }

    pub fn begin_task(&mut self) {
        if !self.turn_started {
            self.user();
        }
    }

    pub fn end_task(&mut self) {
        self.flush();
        self.turn_started = false;
    }

    // When a code-mode script started, so a command it leaves running is tied back to it.
    pub fn script_started(&mut self, id: &str, at: f64) {
        if let Some(&index) = self.pending.get(id) {
            self.calls[index].started_at = Some(at);
        }
    }

    pub fn call(&mut self, id: &str, name: &str, args: &Value, location: &Location) {
        self.call_in_batch(id, name, args, location, false);
    }

    pub fn call_in_batch(
        &mut self,
        id: &str,
        name: &str,
        args: &Value,
        location: &Location,
        same_batch: bool,
    ) {
        self.start_call(id, name, args, location, same_batch, false);
    }

    // A command that ran inside another tool call, such as Codex code mode. It is part of its
    // script, not the script's concurrent sibling, even when it is logged after the script returns.
    // A script can still run several commands at once; `span` is when this one started and ended, in Unix
    // seconds, and every earlier nested command this turn still running at its start ran with it.
    pub fn nested_call(
        &mut self,
        id: &str,
        name: &str,
        args: &Value,
        location: &Location,
        span: Option<(f64, f64)>,
    ) {
        let index = self.calls.len();
        self.start_call(id, name, args, location, false, true);
        if self.calls.len() == index {
            return;
        }
        // The command belongs to the latest code-mode script this turn that started before it did.
        // Code mode logs a command when it ends, which can be after its script returned and a later
        // script started. A script becomes a wrapper only once a command is tied to it.
        let start = span.map(|(start, _)| start);
        let before = |call: &Call| {
            call.started_at
                .zip(start)
                .is_none_or(|(script, command)| script <= command + OVERLAP_SLACK_SECONDS)
        };
        let scripts = || {
            self.calls[..index]
                .iter()
                .rposition(|call| !call.nested && call.tool == "exec")
        };
        let owner = self.calls[..index]
            .iter()
            .rposition(|call| !call.nested && call.tool == "exec" && before(call))
            .or_else(scripts);
        if let Some(owner) = owner {
            self.calls[owner].wrapper = true;
        }
        let Some((start, end)) = span else {
            return;
        };
        for &(earlier_end, earlier) in &self.nested_ends {
            if earlier_end > start + OVERLAP_SLACK_SECONDS {
                self.calls[earlier].parallel = true;
                self.calls[index].parallel = true;
            }
        }
        self.nested_ends.push((end, index));
    }

    fn start_call(
        &mut self,
        id: &str,
        name: &str,
        args: &Value,
        location: &Location,
        same_batch: bool,
        nested: bool,
    ) {
        if !id.is_empty() && self.pending.contains_key(id) {
            return;
        }
        // Streamed formats expose concurrent calls by emitting them before earlier results.
        // Antigravity emits one completed row at a time and supplies the planner batch instead.
        let parallel = !nested && (same_batch || self.in_flight > 0);
        if nested {
            // The enclosing call keeps its own batch.
        } else if parallel {
            self.calls[self.batch_start].parallel = true;
        } else {
            self.batch_start = self.calls.len();
        }
        let script = args.as_str().filter(|_| !nested && name == "exec");
        // Polling a script's cell continues that script, so it is not a step of its own.
        let poll = !nested
            && name == "wait"
            && args["cell_id"]
                .as_str()
                .is_some_and(|cell| self.cells.contains(cell));
        let escalations = script.map(escalation_requests).unwrap_or_default();
        // A logged command answers its script's request to leave the sandbox when it names it.
        let claimed = nested
            && command(args).is_some_and(|command| {
                let command = Some(command.trim().to_owned());
                self.calls.iter_mut().rev().any(|call| {
                    let found = call
                        .escalations
                        .iter()
                        .position(|request| request.command == command);
                    found.map(|n| call.escalations.remove(n)).is_some()
                })
            });
        self.in_flight += usize::from(!nested);
        let (operation, shell, search) = operation(name, args);
        let operation = script
            .and_then(script_tool)
            .map_or(operation, str::to_owned);
        let escalation = claimed || escalated(args);
        let target = if let Some(command) = command(args).filter(|_| shell) {
            command.trim().to_owned()
        } else {
            args.to_string()
        };
        if !id.is_empty() {
            self.pending.insert(id.into(), self.calls.len());
        }
        let access = dataflow::access(&operation, args);
        let dependency = access
            .as_ref()
            .filter(|access| dataflow::consumes_handle(access))
            .and_then(|access| self.producers.get(&access.resource))
            .cloned();
        let signature = similar::signature(shell, &target, args);
        self.calls.push(Call {
            tool: name.strip_prefix("functions.").unwrap_or(name).into(),
            operation,
            target,
            location: location.clone(),
            context: self.context.clone(),
            outcome: Outcome::Pending,
            escalation,
            escalations,
            parallel,
            nested,
            wrapper: false,
            poll,
            started_at: None,
            shell,
            search,
            signature,
            access,
            produced: None,
            dependency,
            elapsed_ms: None,
            exit_code: None,
        });
        self.session.calls += 1;
    }

    pub fn result(&mut self, id: &str, text: &str, failed: bool) {
        self.timed_result(id, text, failed, None, &Value::Null);
    }

    pub fn timed_result(
        &mut self,
        id: &str,
        text: &str,
        failed: bool,
        elapsed_ms: Option<u64>,
        meta: &Value,
    ) {
        if let Some(&index) = self.pending.get(id) {
            let call = &mut self.calls[index];
            if call.tool == "exec"
                && !call.nested
                && let Some(cell) = RUNNING_CELL.captures(text)
            {
                self.cells.insert(cell[1].to_owned());
            }
            if call.outcome == Outcome::Pending && !call.nested {
                self.in_flight -= 1;
            }
            // The structured field names the status exactly; the text match is the fallback.
            // A code-mode event's text is only the command's output, which can print an exit-code line.
            call.exit_code = meta["exit_code"]
                .as_i64()
                .and_then(|code| i32::try_from(code).ok())
                .or_else(|| exit_code(text).filter(|_| !call.nested));
            // A code-mode command has finished, so a session line in its output is printed text, not a receipt.
            let receipt = dataflow::receipt(&call.tool, text).filter(|_| !call.nested);
            if call.outcome == Outcome::Pending
                && let Some(policy) = crate::classifier::POLICY.get()
            {
                let explicit_exit = meta["exit_code"].as_i64();
                let exit = explicit_exit.or(call.exit_code.map(i64::from));
                let mut origin = None;
                let mut running = false;
                if call.shell
                    && explicit_exit.is_none()
                    && let Some(resource @ Resource::ShellSession(_)) = &receipt
                {
                    let mut start = ShellOrigin {
                        output: String::new(),
                        remaining: crate::classifier::ERROR_LIMIT,
                        interrupted: false,
                        command: call.target.clone(),
                        tool: call.tool.clone(),
                        location: call.location.clone(),
                        context: call.context.clone(),
                    };
                    start.append(text);
                    self.shells.insert(resource.clone(), start);
                    running = true;
                } else if let Some(Access {
                    resource: resource @ Resource::ShellSession(_),
                    ..
                }) = &call.access
                    && let Some(start) = self.shells.get_mut(resource)
                {
                    start.append(text);
                    // The body of a running poll can itself print an exit-code line.
                    running = explicit_exit.is_none() && dataflow::shell_receipt(text).is_some();
                    if !running && exit.is_some() {
                        origin = self.shells.remove(resource);
                    }
                }

                let (tool, command, location, context) = match &origin {
                    Some(start) => (
                        &start.tool,
                        Some(start.command.as_str()),
                        &start.location,
                        &start.context,
                    ),
                    None => (
                        &call.tool,
                        call.shell.then_some(call.target.as_str()),
                        &call.location,
                        &call.context,
                    ),
                };
                let code = command.and(exit);
                let interrupted = origin.as_ref().is_some_and(|start| start.interrupted)
                    || meta["interrupted"] == true
                    || meta["is_interrupt"] == true
                    || matches!(
                        meta["status"].as_str(),
                        Some("cancelled" | "canceled" | "aborted" | "interrupted")
                    );
                let mcp_error = call.tool.contains("mcp__")
                    && (text.starts_with("tool call error:") || meta["isError"] == true);
                if !running && (failed || interrupted || mcp_error || code.is_some_and(|c| c != 0))
                {
                    let output = origin.as_ref().map_or(text, |start| start.output.as_str());
                    // Only a code-mode event's fields say it was interrupted; its output is the command's own.
                    let interrupted = interrupted
                        || (!call.nested && crate::classifier::INTERRUPT.is_match(output));
                    let (pattern, shell_line) = policy.pattern(
                        self.harness.unwrap(),
                        tool,
                        command,
                        code,
                        output,
                        interrupted,
                    );
                    let evidence = self.session.patterns.entry(pattern).or_default();
                    evidence.add_attributed(location, context, 1, 0);
                    if let Some(line) = shell_line {
                        *evidence.shell_lines.entry(line).or_default() += 1;
                    }
                }
            }
            call.outcome = classify(text, call.exit_code, failed, call.shell, call.search);
            call.elapsed_ms = elapsed_ms.or(call.elapsed_ms);
            if call.outcome == Outcome::Success
                && let Some(resource) = receipt
            {
                self.producers.insert(
                    resource.clone(),
                    Producer {
                        operation: call.operation.clone(),
                        location: call.location.clone(),
                    },
                );
                call.produced = Some(resource);
            }
        }
    }

    pub fn turn_failure(&mut self, location: &Location, message: &str) {
        let kind = if HARNESS_STOP.is_match(message) {
            Kind::HarnessStop
        } else {
            Kind::TurnFailure
        };
        let context = self.context.clone();
        self.record(kind, vec![], location, &context, 0, 0);
    }

    pub fn usage(&mut self, id: &str, model: &str, input: u64, cached: u64, location: &Location) {
        let mut context = self.context.clone();
        context.set_model(model);
        let record = UsageRecord {
            model: model.to_owned(),
            input,
            cached: cached.min(input),
            location: location.clone(),
            context,
        };
        let index = if id.is_empty() {
            None
        } else {
            self.usage_indices.get(id).copied()
        };
        if let Some(index) = index {
            self.usage[index] = record;
        } else {
            if !id.is_empty() {
                self.usage_indices.insert(id.into(), self.usage.len());
            }
            self.usage.push(record);
        }
    }

    fn record(
        &mut self,
        kind: Kind,
        operations: Vec<String>,
        location: &Location,
        context: &Attribution,
        attempts: u64,
        tokens: u64,
    ) {
        self.evidence(kind, operations)
            .add_attributed(location, context, attempts, tokens);
    }

    fn evidence(&mut self, kind: Kind, operations: Vec<String>) -> &mut Evidence {
        self.session
            .patterns
            .entry(Pattern { kind, operations })
            .or_default()
    }

    fn record_recovery(
        &mut self,
        kind: Kind,
        operations: Vec<String>,
        first: &Call,
        calls: &[&Call],
        recovered: bool,
    ) {
        let evidence = self.evidence(kind, operations);
        evidence.add_attributed(&first.location, &first.context, calls.len() as u64, 0);
        evidence.recovered += u64::from(recovered);
        for elapsed in calls.iter().filter_map(|call| call.elapsed_ms) {
            evidence.timed_calls += 1;
            evidence.observed_ms = evidence.observed_ms.saturating_add(elapsed);
        }
    }

    fn flush(&mut self) {
        let calls = std::mem::take(&mut self.calls);
        if !self.turn_started && !calls.is_empty() {
            self.session.turns += 1;
        }
        self.pending.clear();
        self.nested_ends.clear();
        self.in_flight = 0;
        self.usage_indices.clear();
        for UsageRecord {
            model,
            input,
            cached,
            location,
            context,
        } in std::mem::take(&mut self.usage)
        {
            self.session.usage_records += 1;
            if self
                .previous_usage
                .as_ref()
                .is_some_and(|(prior_model, prior, prior_cached)| {
                    *prior_model == model
                        && *prior >= 8192
                        && *prior_cached >= *prior / 2
                        && input >= *prior - *prior / 4
                        && cached < *prior / 5
                })
            {
                self.record(
                    Kind::CacheMiss,
                    vec![],
                    &location,
                    &context,
                    0,
                    input - cached,
                );
            }
            self.previous_usage = Some((model, input, cached));
        }
        for call in &calls {
            // A request no logged command claimed was declined, or ran a command the script built.
            for request in &call.escalations {
                let operation = request.label.as_ref().unwrap_or(&call.operation).clone();
                self.record(
                    Kind::Sandbox,
                    vec![operation],
                    &call.location,
                    &call.context,
                    1,
                    0,
                );
            }
            if call.escalation || call.outcome == Outcome::Failure(Kind::Sandbox) {
                self.record(
                    Kind::Sandbox,
                    vec![call.operation.clone()],
                    &call.location,
                    &call.context,
                    1,
                    0,
                );
            } else if let Outcome::Failure(kind) = &call.outcome {
                self.record(
                    kind.clone(),
                    failure_operations(call),
                    &call.location,
                    &call.context,
                    1,
                    0,
                );
            }
        }
        // A code-mode script, its commands and its polls are one action: the commands take part in
        // sequences, or the script itself when it logged none.
        let calls: Vec<Call> = calls.into_iter().filter(|call| !call.wrapper).collect();
        // A poll still consumes the handle its script returned, so it keeps that dependency.
        self.record_dependencies(&calls);
        let calls: Vec<Call> = calls.into_iter().filter(|call| !call.poll).collect();
        let completed: Vec<_> = calls
            .iter()
            .filter(|call| call.outcome != Outcome::Pending)
            .collect();
        self.detect_loops(&completed);
        self.record_workflows(&calls);
        self.record_dataflow(&calls);
    }

    fn record_workflows(&mut self, calls: &[Call]) {
        const MAX_LENGTH: usize = 6;

        for segment in calls.split(Call::workflow_boundary) {
            self.record_gapped_workflows(segment);
            for (index, first) in segment.iter().enumerate() {
                let last = (index + MAX_LENGTH).min(segment.len());
                let mut diverse = false;
                for end in index + 1..last {
                    diverse |= segment[end].operation != first.operation;
                    if diverse {
                        let window = &segment[index..=end];
                        self.record(
                            Kind::RepeatedWorkflow,
                            window.iter().map(|call| call.operation.clone()).collect(),
                            &first.location,
                            &first.context,
                            window.len() as u64,
                            0,
                        );
                    }
                }
            }
        }
    }

    fn record_gapped_workflows(&mut self, segment: &[Call]) {
        // Two to four participating calls with one unrelated tool in between.
        for (index, first) in segment.iter().enumerate() {
            let Some(resource) = first.resource() else {
                continue;
            };
            let tail = &segment[index + 1..(index + 5).min(segment.len())];
            let mut window = vec![first];
            let mut skipped = false;
            for call in tail {
                match call.resource() {
                    Some(next) if next == resource => window.push(call),
                    Some(_) if !skipped => {
                        skipped = true;
                        continue;
                    }
                    _ => break,
                }
                if skipped
                    && window
                        .iter()
                        .any(|member| member.operation != first.operation)
                {
                    self.record(
                        Kind::GappedWorkflow,
                        window
                            .iter()
                            .map(|member| member.operation.clone())
                            .collect(),
                        &first.location,
                        &first.context,
                        window.len() as u64,
                        0,
                    );
                }
            }
        }
    }

    fn record_dependencies(&mut self, calls: &[Call]) {
        for call in calls {
            if let Some(producer) = &call.dependency {
                let evidence = self.evidence(
                    Kind::ToolDependency,
                    vec![producer.operation.clone(), call.operation.clone()],
                );
                evidence.add_attributed(&call.location, &call.context, 0, 0);
                evidence
                    .related_location
                    .get_or_insert_with(|| producer.location.clone());
            }
        }
    }

    fn record_dataflow(&mut self, calls: &[Call]) {
        let mut seen_reads = HashSet::new();
        let mut preceding_read: Option<&Call> = None;
        for call in calls {
            if call.outcome != Outcome::Success || call.escalation {
                preceding_read = None;
                continue;
            }
            let Some(path) = call.read_path() else {
                preceding_read = None;
                continue;
            };
            let previously_read = !seen_reads.insert((&call.operation, &call.target));
            if call.parallel || !previously_read {
                preceding_read = None;
                continue;
            }
            if let Some(previous) = preceding_read
                && previous.read_path() != Some(path)
            {
                let evidence = self.evidence(
                    Kind::ParallelCandidate,
                    vec![previous.operation.clone(), call.operation.clone()],
                );
                evidence.add_attributed(&previous.location, &previous.context, 2, 0);
                evidence
                    .related_location
                    .get_or_insert_with(|| call.location.clone());
            }
            preceding_read = Some(call);
        }
    }

    fn detect_loops(&mut self, calls: &[&Call]) {
        let mut last = HashMap::new();
        for (index, call) in calls.iter().enumerate() {
            let key = (&call.operation, &call.target);
            let prior_exact = last.insert(key, index).filter(|&prior| {
                retry_ordered(calls[prior], call)
                    && matches!(calls[prior].outcome, Outcome::Failure(_))
            });
            let prior_adjacent = index.checked_sub(1).filter(|&prior| {
                calls[prior].operation == call.operation
                    && retry_ordered(calls[prior], call)
                    && matches!(calls[prior].outcome, Outcome::Failure(Kind::BadParameters))
                    && matching_anchor(call, calls[prior])
            });
            let near = prior_exact
                .is_none()
                .then(|| near_retry(call, &calls[..index]))
                .flatten();
            if let Some((kind, previous)) = prior_exact
                .map(|i| (Kind::Retry, calls[i]))
                .or_else(|| near.map(|prior| (Kind::NearRetry, prior)))
                .or_else(|| prior_adjacent.map(|i| (Kind::Retry, calls[i])))
            {
                self.record_recovery(
                    kind,
                    failure_operations(previous),
                    previous,
                    &[call],
                    call.outcome == Outcome::Success,
                );
            }
        }
        let mut index = 0;
        while index < calls.len() {
            let remaining = &calls[index..];
            let mut cycle = None;
            for width in 1..=4 {
                let minimum = if width == 1 { 3 } else { 2 };
                let repetitions = remaining
                    .chunks_exact(width)
                    .take_while(|chunk| {
                        chunk
                            .iter()
                            .zip(remaining)
                            .all(|(a, b)| a.operation == b.operation && a.target == b.target)
                    })
                    .count();
                if repetitions >= minimum {
                    cycle = Some((width, repetitions));
                    break;
                }
            }
            if let Some((width, repetitions)) = cycle {
                let steps = remaining[..width]
                    .iter()
                    .map(|call| call.operation.clone())
                    .collect();
                self.record_recovery(
                    Kind::Cycle,
                    steps,
                    remaining[0],
                    &remaining[width..repetitions * width],
                    false,
                );
                index += repetitions * width;
            } else {
                index += 1;
            }
        }
    }

    pub fn finish(mut self, id: String) -> Session {
        self.flush();
        self.session.id = id;
        self.session.temporary &= !self.session.code_review;
        self.session
    }
}

fn retry_ordered(previous: &Call, current: &Call) -> bool {
    !previous.parallel && !current.parallel
}

fn matching_anchor(left: &Call, right: &Call) -> bool {
    left.signature
        .as_ref()
        .zip(right.signature.as_ref())
        .is_some_and(|(left, right)| left.same_target(right))
}

fn near_retry<'a>(call: &Call, previous: &[&'a Call]) -> Option<&'a Call> {
    let signature = call.signature.as_ref()?;
    let prior = previous.iter().rev().take(8).copied().find(|prior| {
        prior.operation == call.operation
            && prior
                .signature
                .as_ref()
                .is_some_and(|old| signature.same_target(old))
    })?;
    if let Outcome::Failure(prior_kind) = &prior.outcome
        && retry_ordered(prior, call)
        && (call.outcome == Outcome::Success
            || call.outcome == Outcome::Failure(prior_kind.clone()))
        && prior
            .signature
            .as_ref()
            .is_some_and(|old| signature.options_are_close(old))
    {
        Some(prior)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
