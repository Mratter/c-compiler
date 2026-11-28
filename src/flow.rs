use crate::{
    ast::{Expr, Local},
    parser::{InitialValue, Stmt},
};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub enum Target {
    Block(usize),
    Label(usize),
}
pub enum Action<'a> {
    Eval(&'a Expr),
    Init(&'a Local, &'a [InitialValue]),
}
pub enum End<'a> {
    Return(Option<&'a Expr>),
    Goto(Target),
    If(&'a Expr, Target, Target),
    Switch(&'a Expr, Vec<(u64, Target)>, Target),
    // A computed goto: the value is a label address, any label may follow.
    Indirect(&'a Expr),
}
pub struct Block<'a> {
    pub actions: Vec<Action<'a>>,
    pub end: End<'a>,
}
pub struct Graph<'a> {
    pub blocks: Vec<Block<'a>>,
    pub entry: Target,
    labels: HashMap<usize, Target>,
}

impl<'a> Graph<'a> {
    // Block 0 is the fall-through exit of the statement list.
    pub fn build(stmt: &'a Stmt) -> Self {
        Self::build_slice(std::slice::from_ref(stmt))
    }
    pub fn build_slice(stmts: &'a [Stmt]) -> Self {
        let mut g = Self {
            blocks: Vec::new(),
            entry: Target::Block(0),
            labels: HashMap::new(),
        };
        let exit = g.block(None, End::Return(None));
        g.entry = stmts.iter().rev().fold(exit, |cont, s| g.lower(s, cont));
        g
    }
    // The block of every label, for label values.
    pub fn label_blocks(&self) -> HashMap<usize, usize> {
        self.labels
            .keys()
            .filter_map(|&l| Some((l, self.resolve(Target::Label(l)).ok()?)))
            .collect()
    }
    pub fn resolve(&self, mut target: Target) -> Result<usize, String> {
        for _ in 0..=self.labels.len() {
            match target {
                Target::Block(id) => return Ok(id),
                Target::Label(l) => {
                    target = *self
                        .labels
                        .get(&l)
                        .ok_or("jump crosses expression boundary")?
                }
            }
        }
        Err("invalid control-flow label cycle".into())
    }
    fn block(&mut self, action: Option<Action<'a>>, end: End<'a>) -> Target {
        let index = self.blocks.len();
        self.blocks.push(Block {
            actions: action.into_iter().collect(),
            end,
        });
        Target::Block(index)
    }
    fn lower(&mut self, s: &'a Stmt, next: Target) -> Target {
        match s {
            Stmt::Block(stmts) => stmts.iter().rev().fold(next, |cont, s| self.lower(s, cont)),
            Stmt::Return(e) => self.block(None, End::Return(e.as_ref())),
            Stmt::Eval(e) => self.block(Some(Action::Eval(e)), End::Goto(next)),
            Stmt::Initialize(v, entries) => {
                self.block(Some(Action::Init(v, entries)), End::Goto(next))
            }
            Stmt::If(e, yes, no) => {
                let a = self.lower(yes, next);
                let b = no.as_deref().map_or(next, |s| self.lower(s, next));
                self.block(None, End::If(e, a, b))
            }
            Stmt::Jump(l) => self.block(None, End::Goto(Target::Label(*l))),
            Stmt::IndirectJump(e) => self.block(None, End::Indirect(e)),
            Stmt::Label(l, body) => {
                let t = self.lower(body, next);
                self.labels.insert(*l, t);
                t
            }
            Stmt::Switch {
                value,
                cases,
                default,
                end,
                body,
            } => {
                self.labels.insert(*end, next);
                self.lower(body, next);
                self.block(
                    None,
                    End::Switch(
                        value,
                        cases.iter().map(|(v, l)| (*v, Target::Label(*l))).collect(),
                        default.map_or(next, Target::Label),
                    ),
                )
            }
            Stmt::Loop {
                end,
                next: again,
                init,
                cond,
                step,
                body,
                post,
            } => {
                let head = self.block(None, End::Goto(next));
                let advance = step
                    .as_ref()
                    .map_or(head, |e| self.block(Some(Action::Eval(e)), End::Goto(head)));
                self.labels.insert(*end, next);
                self.labels.insert(*again, advance);
                let body = self.lower(body, advance);
                let Target::Block(id) = head else {
                    unreachable!()
                };
                self.blocks[id].end = cond
                    .as_ref()
                    .map_or(End::Goto(body), |e| End::If(e, body, next));
                let start = if *post { body } else { head };
                init.as_deref().map_or(start, |s| self.lower(s, start))
            }
        }
    }
}
