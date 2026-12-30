//! Options of an `ask` are answers for the agent's next run, never stage moves or factory actions.

use std::sync::LazyLock;

use fancy_regex::Regex;

use super::errors::RunError;
use super::pattern;

const WORD: &str = "[A-Za-z0-9_]";
const EDGE: &str = "(?:(?<=[A-Za-z0-9_])(?![A-Za-z0-9_])|(?<![A-Za-z0-9_])(?=[A-Za-z0-9_]))";
const DIGIT: &str = "[0-9]";

const JS_SPACE: &str = r"[\t\n\x{0B}\x{0C}\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";

fn js_pattern(source: &str) -> Option<Regex> {
    pattern(&source.replace(r"\s", JS_SPACE))
}

fn compiled(sources: &[String]) -> Vec<Regex> {
    sources
        .iter()
        .filter_map(|source| js_pattern(source))
        .collect()
}

fn ticket_verb() -> String {
    format!("(?:discard|clos|park|archiv){WORD}*")
}

fn stage_move_sources() -> Vec<String> {
    let verb = ticket_verb();
    vec![
        format!(r"(?i){EDGE}back to (?:the )?brief{EDGE}"),
        format!(
            r"(?i){EDGE}send(?:s|ing)?{EDGE}(?:\s+{WORD}+){{0,2}}\s+back\s+to\s+(?:the\s+)?(?:brief|build|verify|review|intake){EDGE}"
        ),
        format!(r"(?i){EDGE}{verb}{EDGE}(?:\s+{WORD}+){{0,2}}\s+(?:ticket|issue|brief){EDGE}"),
        format!(r"(?i)^\s*{verb}\s*(?::|-|$)"),
    ]
}

fn ticket_ref() -> String {
    format!(
        "(?:#{DIGIT}+|(?:ticket|issue|pr|pull\\s+request)\\s+#?{DIGIT}+|\
         (?!(?:19|20){DIGIT}{DIGIT}{EDGE}){DIGIT}{{3,}}{EDGE}\
         (?!\\s+(?:more|ms|milliseconds?|seconds?|minutes?|hours?|days?|weeks?|months?|years?|\
         rounds?|times?|runs?|attempts?|retries){EDGE}))"
    )
}

fn waiting_source() -> String {
    let reference = ticket_ref();
    format!(
        "(?i){EDGE}(?:wait(?:s|ing)?|hold(?:s|ing)?|pause|blocked){EDGE}(?:\\s+{WORD}+){{0,3}}?\
         \\s+(?:for|on|until|by)\\s+{reference}|\
         {EDGE}(?:start|begin|resume|continue|build){EDGE}[^.]*?{EDGE}after\\s+{reference}"
    )
}

fn factory_action_sources() -> Vec<String> {
    [
        format!(r"{EDGE}waiv{WORD}*"),
        format!(r"{EDGE}(?:drop|skip)(?:s|ping|ped)?{EDGE}[^.]*?{EDGE}(?:criteri{WORD}+|c{DIGIT}+){EDGE}"),
        format!(
            r"{EDGE}accept(?:s|ing)?\s+(?:anyway|it|this|the\s+(?:ticket|patch|result|pr|criteri{WORD}+)){EDGE}"
        ),
        format!(r"{EDGE}pass(?:es|ing)?\s+(?:this|it|the\s+(?:ticket|verification|check|review)){EDGE}"),
        format!(r"{EDGE}mov{WORD}*{EDGE}[^.]*{EDGE}follow-?\s?up{EDGE}"),
        format!(r"{EDGE}i\s+(?:ticked|dropped|waived){EDGE}"),
        r"^\s*done\s*:".to_owned(),
    ]
    .into_iter()
    .map(|source| format!("(?i){source}"))
    .collect()
}

static STAGE_MOVES: LazyLock<Vec<Regex>> = LazyLock::new(|| compiled(&stage_move_sources()));
static WAIT_FOR_TICKET: LazyLock<Option<Regex>> = LazyLock::new(|| js_pattern(&waiting_source()));
static FACTORY_ACTIONS: LazyLock<Vec<Regex>> =
    LazyLock::new(|| compiled(&factory_action_sources()));

/// The patterns ignore case the way JavaScript did: there the long s is no `s` and the Kelvin sign no `k`.
fn matches(regex: &Regex, option: &str) -> bool {
    let ascii_cased = option.replace(['\u{17F}', '\u{212A}'], "\u{E9}");
    regex.is_match(&ascii_cased).unwrap_or(true)
}

fn offending<'a>(options: &'a [String], regexes: &[&Regex]) -> Option<&'a String> {
    options
        .iter()
        .find(|option| regexes.iter().any(|regex| matches(regex, option)))
}

/// Refuses an option that promises a stage move, waits for another ticket or promises a factory action.
pub fn lint_options(options: &[String]) -> Result<(), RunError> {
    let moves: Vec<&Regex> = STAGE_MOVES.iter().collect();
    if let Some(option) = offending(options, &moves) {
        return Err(RunError::OptionRefused(format!(
            "Option \"{option}\" promises a move an answer cannot make: Back to Brief is already on the card. \
             Write options as answers for your next run."
        )));
    }
    let waiting: Vec<&Regex> = WAIT_FOR_TICKET.iter().collect();
    if let Some(option) = offending(options, &waiting) {
        return Err(RunError::OptionRefused(format!(
            "Option \"{option}\" offers waiting for another ticket: \
             a blocked ticket already waits by itself before Build. \
             Write options as answers for your next run."
        )));
    }
    let actions: Vec<&Regex> = FACTORY_ACTIONS.iter().collect();
    if let Some(option) = offending(options, &actions) {
        return Err(RunError::OptionRefused(format!(
            "Option \"{option}\" promises a factory action, but a plain option is only a note to you. \
             Pass the action as `suggestion` ({{choice: \"drop-criteria\", criteria: [ids]}}, \"accept-anyway\" or \
             \"back-to-brief\") and write plain options as answers for your next run."
        )));
    }
    Ok(())
}

/// How many patterns compiled, so a test can tell a broken pattern from a missing match.
pub fn compiled_patterns() -> (usize, usize, usize) {
    (
        STAGE_MOVES.len(),
        usize::from(WAIT_FOR_TICKET.is_some()),
        FACTORY_ACTIONS.len(),
    )
}
