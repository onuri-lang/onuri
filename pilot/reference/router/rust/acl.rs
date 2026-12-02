//! The access list: an ordered list of rules, checked on every packet after its checksum.
//!
//! A rule matches a packet whose source lies in `src/src_len` and whose destination lies in
//! `dst/dst_len`. The first rule that matches decides; a packet no rule matches is permitted.

use crate::codes::{Error, MAX_RULES, Result, covers, valid_prefix};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub permit: u32,
    pub src: u32,
    pub src_len: u32,
    pub dst: u32,
    pub dst_len: u32,
}

impl Rule {
    fn matches(&self, src: u32, dst: u32) -> bool {
        covers(self.src, self.src_len, src) && covers(self.dst, self.dst_len, dst)
    }
}

#[derive(Debug, Default)]
pub struct AccessList {
    rules: Vec<Rule>,
}

impl AccessList {
    pub fn new() -> Self {
        Self::default()
    }

    /// ACL: checks in the order of the text, then appends the rule.
    pub fn add(&mut self, rule: Rule) -> Result<()> {
        if rule.permit > 1
            || !valid_prefix(rule.src, rule.src_len)
            || !valid_prefix(rule.dst, rule.dst_len)
        {
            return Err(Error::BadArg);
        }
        if self.rules.len() == MAX_RULES {
            return Err(Error::Full);
        }
        self.rules.push(rule);
        Ok(())
    }

    /// Whether a packet from `src` to `dst` may pass: the first matching rule decides.
    pub fn permits(&self, src: u32, dst: u32) -> bool {
        match self.rules.iter().find(|r| r.matches(src, dst)) {
            Some(rule) => rule.permit == 1,
            None => true,
        }
    }
}
