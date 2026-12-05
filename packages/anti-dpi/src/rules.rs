//! Per-host desync overrides.
//!
//! The strategy is applied to every TLS ClientHello by default. Rules let the
//! caller skip known-good hosts or force desync on specific ones, matched by
//! the SNI host name with simple `*` wildcard support (e.g. `*.example.com`).

/// What to do for a host when a rule matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// No rule matched; fall back to the global setting.
    Default,
    /// Never desync this host.
    Skip,
    /// Always desync this host.
    Force,
}

/// A single host pattern rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pattern: String,
    skip: bool,
}

impl Rule {
    /// A rule that disables desync for matching hosts.
    pub fn skip(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_ascii_lowercase(),
            skip: true,
        }
    }

    /// A rule that forces desync for matching hosts.
    pub fn force(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_ascii_lowercase(),
            skip: false,
        }
    }

    fn matches(&self, host: &str) -> bool {
        wildcard_match(&self.pattern, host)
    }
}

/// Ordered set of rules; the first match wins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    rules: Vec<Rule>,
}

impl Rules {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a rule (later rules only apply if none earlier matched).
    pub fn add(&mut self, rule: Rule) {
        self.rules.push(rule);
    }

    /// Resolve the decision for `host` (case-insensitive).
    pub fn decide(&self, host: &str) -> Decision {
        let host = host.to_ascii_lowercase();
        for rule in &self.rules {
            if rule.matches(&host) {
                return if rule.skip {
                    Decision::Skip
                } else {
                    Decision::Force
                };
            }
        }
        Decision::Default
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

/// Match `pattern` against `text` where `*` matches any run of characters.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    // Two-pointer glob match; O(n*m) worst case but patterns are tiny.
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_skip() {
        let mut r = Rules::new();
        r.add(Rule::skip("ok.example"));
        assert_eq!(r.decide("ok.example"), Decision::Skip);
        assert_eq!(r.decide("other.example"), Decision::Default);
    }

    #[test]
    fn case_insensitive() {
        let mut r = Rules::new();
        r.add(Rule::skip("OK.Example"));
        assert_eq!(r.decide("ok.example"), Decision::Skip);
    }

    #[test]
    fn wildcard_subdomain() {
        let mut r = Rules::new();
        r.add(Rule::force("*.google.com"));
        assert_eq!(r.decide("www.google.com"), Decision::Force);
        assert_eq!(r.decide("mail.google.com"), Decision::Force);
        assert_eq!(r.decide("google.com"), Decision::Default);
    }

    #[test]
    fn first_match_wins() {
        let mut r = Rules::new();
        r.add(Rule::skip("a.example"));
        r.add(Rule::force("a.example"));
        assert_eq!(r.decide("a.example"), Decision::Skip);
    }

    #[test]
    fn wildcard_all() {
        let mut r = Rules::new();
        r.add(Rule::skip("*"));
        assert_eq!(r.decide("anything.at.all"), Decision::Skip);
    }

    #[test]
    fn wildcard_matches_empty_tail() {
        assert!(super::wildcard_match("a*", "a"));
        assert!(super::wildcard_match("*", ""));
        assert!(!super::wildcard_match("ab", "a"));
    }
}
