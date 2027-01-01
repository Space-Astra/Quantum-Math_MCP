//! Authentic Lean 4 Syntax Parser (Unicode & ASCII) for Terms, Types, Declarations, and Tactic Scripts.
//!
//! Parses:
//! - Expressions/Types: `∀ (x : Nat), x + 0 = x`, `P ∧ Q → Q ∧ P`, `∃ (x : Nat), x = 0`, `fun (x : P) => x`, `a + b * c`, `Eq.refl a`
//! - Declarations: `def`, `theorem`, `lemma`, `example`, `axiom`, `#check`, `#eval`, `#print`
//! - Tactic blocks: `:= by intro h; cases h; constructor; exact ...` (semicolon or newline separated!)

use crate::lean::term::Term;
use crate::safety::{MathError, MathResult};

#[derive(Debug, Clone)]
pub enum Decl {
    Axiom {
        name: String,
        params: Vec<(String, Term)>,
        ty: Term,
    },
    Def {
        name: String,
        params: Vec<(String, Term)>,
        ret_ty: Term,
        body: Term,
    },
    Theorem {
        name: String,
        params: Vec<(String, Term)>,
        goal: Term,
        proof: TheoremProof,
    },
    Inductive {
        name: String,
        params: Vec<(String, Term)>,
        ctors: Vec<(String, Term)>,
    },
    Structure {
        name: String,
        params: Vec<(String, Term)>,
        fields: Vec<(String, Term)>,
    },
    Check(Term),
    Eval(Term),
    Reduce(Term),
    Print(String),
    PrintAxioms(String),
}

#[derive(Debug, Clone)]
pub enum TheoremProof {
    Term(Term),
    Tactics(Vec<String>),
}

/// Real Lean 4 file preamble metadata recorded while adapting `.lean` scripts.
#[derive(Debug, Clone, Default)]
pub struct LeanScriptMeta {
    pub imports: Vec<String>,
    pub opens: Vec<String>,
    pub options: Vec<String>,
    pub ignored_directives: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum LTok {
    Ident(String),
    Nat(u64),
    // Keywords
    Prop, Type, Forall, Exists, Fun, Let, In, By, If, Then, Else,
    Theorem, Lemma, Example, Def, Abbrev, Axiom, Inductive, Structure, Where,
    HashCheck, HashEval, HashPrint, HashReduce,
    // Punctuation & Operators
    Colon, Assign, FatArrow, Arrow, Iff,
    And, Or, Not, Eq, Ne, Lt, Le, Gt, Ge,
    Plus, Minus, Star, Slash, Percent, Caret,
    LParen, RParen, LBrace, RBrace, LBracket, RBracket, LAngle, RAngle, Comma, Semicolon,
    Eof,
}

fn tokenize_lean(input: &str) -> MathResult<Vec<LTok>> {
    // Strip `-- line comments` and `/- block comments -/`
    let cleaned = strip_lean_comments(input);
    let cs: Vec<char> = cleaned.chars().collect();
    let mut i = 0;
    let mut toks = Vec::new();

    while i < cs.len() {
        let ch = cs[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '#' {
            i += 1;
            let st = i;
            while i < cs.len() && cs[i].is_alphabetic() { i += 1; }
            let cmd: String = cs[st..i].iter().collect();
            match cmd.as_str() {
                "check" => toks.push(LTok::HashCheck),
                "eval" => toks.push(LTok::HashEval),
                "print" => toks.push(LTok::HashPrint),
                "reduce" => toks.push(LTok::HashReduce),
                _ => return Err(MathError::Parse(format!("Unknown Lean command '#{cmd}'."))),
            }
            continue;
        }
        if ch.is_ascii_digit() {
            let st = i;
            while i < cs.len() && cs[i].is_ascii_digit() { i += 1; }
            let s: String = cs[st..i].iter().collect();
            let v = s.parse::<u64>().map_err(|_| MathError::Parse(format!("Invalid Nat literal '{s}'.")))?;
            toks.push(LTok::Nat(v));
            continue;
        }
        // Unicode Lean 4 math symbols
        match ch {
            '∀' => { toks.push(LTok::Forall); i += 1; continue; }
            '∃' => { toks.push(LTok::Exists); i += 1; continue; }
            'λ' => { toks.push(LTok::Fun); i += 1; continue; }
            '→' => { toks.push(LTok::Arrow); i += 1; continue; }
            '↦' => { toks.push(LTok::FatArrow); i += 1; continue; }
            '↔' => { toks.push(LTok::Iff); i += 1; continue; }
            '∧' => { toks.push(LTok::And); i += 1; continue; }
            '∨' => { toks.push(LTok::Or); i += 1; continue; }
            '¬' => { toks.push(LTok::Not); i += 1; continue; }
            '≠' => { toks.push(LTok::Ne); i += 1; continue; }
            '≤' => { toks.push(LTok::Le); i += 1; continue; }
            '≥' => { toks.push(LTok::Ge); i += 1; continue; }
            'ℕ' => { toks.push(LTok::Ident("Nat".into())); i += 1; continue; }
            'ℤ' => { toks.push(LTok::Ident("Int".into())); i += 1; continue; }
            'ℝ' => { toks.push(LTok::Ident("Real".into())); i += 1; continue; }
            '⟨' => { toks.push(LTok::LAngle); i += 1; continue; }
            '⟩' => { toks.push(LTok::RAngle); i += 1; continue; }
            _ => {}
        }
        if ch.is_alphabetic() || ch == '_' {
            let st = i;
            i += 1;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_' || cs[i] == '.' || cs[i] == '\'') {
                i += 1;
            }
            let w: String = cs[st..i].iter().collect();
            match w.as_str() {
                "Prop" => toks.push(LTok::Prop),
                "Type" => toks.push(LTok::Type),
                "forall" => toks.push(LTok::Forall),
                "exists" => toks.push(LTok::Exists),
                "fun" => toks.push(LTok::Fun),
                "let" => toks.push(LTok::Let),
                "in" => toks.push(LTok::In),
                "by" => toks.push(LTok::By),
                "if" => toks.push(LTok::If),
                "then" => toks.push(LTok::Then),
                "else" => toks.push(LTok::Else),
                "theorem" => toks.push(LTok::Theorem),
                "lemma" => toks.push(LTok::Lemma),
                "example" => toks.push(LTok::Example),
                "def" => toks.push(LTok::Def),
                "abbrev" => toks.push(LTok::Abbrev),
                "axiom" => toks.push(LTok::Axiom),
                "inductive" => toks.push(LTok::Inductive),
                "structure" => toks.push(LTok::Structure),
                "where" => toks.push(LTok::Where),
                _ => toks.push(LTok::Ident(w)),
            }
            continue;
        }

        let nxt = cs.get(i + 1).copied();
        let nxt2 = cs.get(i + 2).copied();
        match (ch, nxt, nxt2) {
            ('<', Some('-'), Some('>')) | ('<', Some('='), Some('>')) => { toks.push(LTok::Iff); i += 3; }
            (':', Some('='), _) => { toks.push(LTok::Assign); i += 2; }
            ('=', Some('>'), _) => { toks.push(LTok::FatArrow); i += 2; }
            ('-', Some('>'), _) => { toks.push(LTok::Arrow); i += 2; }
            ('/', Some('\\'), _) | ('&', Some('&'), _) => { toks.push(LTok::And); i += 2; }
            ('\\', Some('/'), _) | ('|', Some('|'), _) => { toks.push(LTok::Or); i += 2; }
            ('!', Some('='), _) => { toks.push(LTok::Ne); i += 2; }
            ('<', Some('='), _) => { toks.push(LTok::Le); i += 2; }
            ('>', Some('='), _) => { toks.push(LTok::Ge); i += 2; }
            ('=', Some('='), _) => { toks.push(LTok::Eq); i += 2; }
            ('=', _, _) => { toks.push(LTok::Eq); i += 1; }
            ('<', _, _) => { toks.push(LTok::Lt); i += 1; }
            ('>', _, _) => { toks.push(LTok::Gt); i += 1; }
            (':', _, _) => { toks.push(LTok::Colon); i += 1; }
            ('&', _, _) => { toks.push(LTok::And); i += 1; }
            ('|', _, _) => { toks.push(LTok::Or); i += 1; }
            ('~', _, _) | ('!', _, _) => { toks.push(LTok::Not); i += 1; }
            ('+', _, _) => { toks.push(LTok::Plus); i += 1; }
            ('-', _, _) => { toks.push(LTok::Minus); i += 1; }
            ('*', _, _) => { toks.push(LTok::Star); i += 1; }
            ('/', _, _) => { toks.push(LTok::Slash); i += 1; }
            ('%', _, _) => { toks.push(LTok::Percent); i += 1; }
            ('^', _, _) => { toks.push(LTok::Caret); i += 1; }
            ('(', _, _) => { toks.push(LTok::LParen); i += 1; }
            (')', _, _) => { toks.push(LTok::RParen); i += 1; }
            ('{', _, _) => { toks.push(LTok::LBrace); i += 1; }
            ('}', _, _) => { toks.push(LTok::RBrace); i += 1; }
            ('[', _, _) => { toks.push(LTok::LBracket); i += 1; }
            (']', _, _) => { toks.push(LTok::RBracket); i += 1; }
            (',', _, _) => { toks.push(LTok::Comma); i += 1; }
            (';', _, _) => { toks.push(LTok::Semicolon); i += 1; }
            (other, _, _) => return Err(MathError::Parse(format!("Unexpected Lean character '{other}'."))),
        }
    }
    toks.push(LTok::Eof);
    Ok(toks)
}

fn strip_lean_comments(input: &str) -> String {
    let cs: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut block_depth = 0usize;
    while i < cs.len() {
        if block_depth == 0 && i + 1 < cs.len() && cs[i] == '-' && cs[i + 1] == '-' {
            while i < cs.len() && cs[i] != '\n' { i += 1; }
        } else if i + 1 < cs.len() && cs[i] == '/' && cs[i + 1] == '-' {
            block_depth += 1;
            i += 2;
        } else if block_depth > 0 && i + 1 < cs.len() && cs[i] == '-' && cs[i + 1] == '/' {
            block_depth -= 1;
            i += 2;
        } else if block_depth == 0 {
            out.push(cs[i]);
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

const KNOWN_GLOBAL_CONSTS: &[&str] = &[
    "True", "True.intro", "False", "False.elim",
    "And", "And.intro", "And.left", "And.right",
    "Or", "Or.inl", "Or.inr", "Or.elim",
    "Not", "Iff", "Iff.intro", "Iff.mp", "Iff.mpr",
    "Exists", "Exists.intro", "Exists.elim",
    "Eq", "Eq.refl", "Eq.symm", "Eq.trans", "Eq.subst", "congrArg", "funext", "propext", "rfl",
    "Nat", "Nat.zero", "Nat.succ", "Nat.rec", "Nat.add", "Nat.mul", "Nat.sub", "Nat.pow",
    "Nat.div", "Nat.mod", "Nat.gcd", "Nat.beq", "Nat.ble", "Nat.le", "Nat.lt",
    "Int", "Real", "Bool", "Bool.true", "Bool.false", "Bool.not", "Bool.and", "Bool.or", "ite",
    "Prod", "Prod.mk", "Prod.fst", "Prod.snd",
    "Sum", "Sum.inl", "Sum.inr", "Sum.elim",
    "Option", "Option.none", "Option.some",
    "List", "List.nil", "List.cons", "List.length", "List.append",
    "Add", "Sub", "Mul", "Div", "Pow", "Neg", "LT", "LE", "GT", "GE", "Ne",
    "Classical.em", "Nat.add_zero", "Nat.zero_add", "Nat.add_comm", "Nat.add_assoc",
    "Nat.mul_comm", "Nat.mul_one", "Nat.one_mul", "Nat.mul_zero", "Nat.mul_add", "Nat.add_mul",
    "Nat.le_refl", "Nat.le_trans", "Nat.zero_le", "Nat.add_right_cancel",
    "Int.add_comm", "Int.add_assoc", "Int.mul_comm", "Real.add_comm", "Real.mul_comm",
    "sq_nonneg", "le_refl", "lt_irrefl", "not_not", "and_comm", "or_comm", "imp_self",
];

struct LParser {
    toks: Vec<LTok>,
    pos: usize,
    bound: Vec<String>,
    known_globals: Vec<String>,
}

impl LParser {
    fn new(toks: Vec<LTok>, globals: Vec<String>) -> Self {
        Self { toks, pos: 0, bound: Vec::new(), known_globals: globals }
    }

    fn peek(&self) -> &LTok { self.toks.get(self.pos).unwrap_or(&LTok::Eof) }
    fn next(&mut self) -> LTok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() { self.pos += 1; }
        t
    }

    fn is_global(&self, name: &str) -> bool {
        if self.bound.iter().any(|b| b == name) {
            return false;
        }
        KNOWN_GLOBAL_CONSTS.contains(&name) || self.known_globals.iter().any(|g| g == name)
    }

    fn parse_term(&mut self) -> MathResult<Term> {
        match self.peek() {
            LTok::Forall => self.parse_forall(),
            LTok::Exists => self.parse_exists(),
            LTok::Fun => self.parse_fun(),
            LTok::Let => self.parse_let(),
            LTok::If => self.parse_if(),
            _ => self.parse_iff(),
        }
    }

    fn parse_if(&mut self) -> MathResult<Term> {
        self.next(); // consume if
        let cond = self.parse_term()?;
        if !matches!(self.next(), LTok::Then) {
            return Err(MathError::Parse("Expected 'then' in if-then-else expression.".into()));
        }
        let then_br = self.parse_term()?;
        if !matches!(self.next(), LTok::Else) {
            return Err(MathError::Parse("Expected 'else' in if-then-else expression.".into()));
        }
        let else_br = self.parse_term()?;
        Ok(Term::app3(Term::cnst("ite"), cond, then_br, else_br))
    }

    fn parse_binders(&mut self, stop_on: &[LTok]) -> MathResult<Vec<(String, Term)>> {
        let mut binders = Vec::new();
        while !stop_on.contains(self.peek()) && !matches!(self.peek(), LTok::Eof) {
            if matches!(self.peek(), LTok::LParen | LTok::LBrace) {
                let close = if matches!(self.next(), LTok::LParen) { LTok::RParen } else { LTok::RBrace };
                let mut names = Vec::new();
                while let LTok::Ident(n) = self.peek().clone() {
                    self.next();
                    names.push(n);
                }
                if names.is_empty() {
                    return Err(MathError::Parse("Expected variable name inside binder '(x : T)'.".into()));
                }
                if !matches!(self.next(), LTok::Colon) {
                    return Err(MathError::Parse("Expected ':' in typed binder '(x : T)'.".into()));
                }
                let ty = self.parse_term()?;
                if self.next() != close {
                    return Err(MathError::Parse("Unclosed binder delimiter.".into()));
                }
                for n in names {
                    self.bound.push(n.clone());
                    binders.push((n, ty.clone()));
                }
            } else if let LTok::Ident(n) = self.peek().clone() {
                self.next();
                let mut names = vec![n];
                while let LTok::Ident(n2) = self.peek().clone() {
                    self.next();
                    names.push(n2);
                }
                let ty = if matches!(self.peek(), LTok::Colon) {
                    self.next();
                    self.parse_term()?
                } else {
                    Term::cnst("Nat")
                };
                for nm in names {
                    self.bound.push(nm.clone());
                    binders.push((nm, ty.clone()));
                }
                break;
            } else {
                break;
            }
        }
        Ok(binders)
    }

    fn parse_forall(&mut self) -> MathResult<Term> {
        self.next(); // consume forall
        let saved = self.bound.len();
        let binders = self.parse_binders(&[LTok::Comma])?;
        if !matches!(self.next(), LTok::Comma) {
            return Err(MathError::Parse("Expected ',' after ∀ binders.".into()));
        }
        let mut body = self.parse_term()?;
        self.bound.truncate(saved);
        for (p, ty) in binders.into_iter().rev() {
            body = Term::pi(p, ty, body);
        }
        Ok(body)
    }

    fn parse_exists(&mut self) -> MathResult<Term> {
        self.next(); // consume exists
        let saved = self.bound.len();
        let binders = self.parse_binders(&[LTok::Comma])?;
        if !matches!(self.next(), LTok::Comma) {
            return Err(MathError::Parse("Expected ',' after ∃ binders.".into()));
        }
        let mut body = self.parse_term()?;
        self.bound.truncate(saved);
        for (p, ty) in binders.into_iter().rev() {
            body = Term::exists(p, ty, body);
        }
        Ok(body)
    }

    fn parse_fun(&mut self) -> MathResult<Term> {
        self.next(); // consume fun
        let saved = self.bound.len();
        let binders = self.parse_binders(&[LTok::FatArrow, LTok::Comma])?;
        if !matches!(self.next(), LTok::FatArrow | LTok::Comma) {
            return Err(MathError::Parse("Expected '=>' after fun binders.".into()));
        }
        let mut body = self.parse_term()?;
        self.bound.truncate(saved);
        for (p, ty) in binders.into_iter().rev() {
            body = Term::lam(p, ty, body);
        }
        Ok(body)
    }

    fn parse_let(&mut self) -> MathResult<Term> {
        self.next(); // consume let
        let LTok::Ident(name) = self.next() else {
            return Err(MathError::Parse("Expected identifier after 'let'.".into()));
        };
        let ty = if matches!(self.peek(), LTok::Colon) {
            self.next();
            self.parse_term()?
        } else {
            Term::cnst("Nat")
        };
        if !matches!(self.next(), LTok::Assign) {
            return Err(MathError::Parse("Expected ':=' in let-expression.".into()));
        }
        let val = self.parse_term()?;
        if matches!(self.peek(), LTok::Semicolon | LTok::In) {
            self.next();
        }
        self.bound.push(name.clone());
        let body = self.parse_term()?;
        self.bound.pop();
        Ok(Term::Let {
            name,
            ty: Box::new(ty),
            val: Box::new(val),
            body: Box::new(body),
        })
    }

    fn parse_iff(&mut self) -> MathResult<Term> {
        let mut lhs = self.parse_arrow()?;
        while matches!(self.peek(), LTok::Iff) {
            self.next();
            let rhs = self.parse_arrow()?;
            lhs = Term::iff(lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_arrow(&mut self) -> MathResult<Term> {
        let lhs = self.parse_or()?;
        if matches!(self.peek(), LTok::Arrow) {
            self.next();
            let rhs = self.parse_term()?;
            Ok(Term::arrow(lhs, rhs))
        } else {
            Ok(lhs)
        }
    }

    fn parse_or(&mut self) -> MathResult<Term> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek(), LTok::Or) {
            self.next();
            lhs = Term::or(lhs, self.parse_and()?);
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> MathResult<Term> {
        let mut lhs = self.parse_not()?;
        while matches!(self.peek(), LTok::And) {
            self.next();
            lhs = Term::and(lhs, self.parse_not()?);
        }
        Ok(lhs)
    }

    fn parse_not(&mut self) -> MathResult<Term> {
        if matches!(self.peek(), LTok::Not) {
            self.next();
            Ok(Term::not(self.parse_not()?))
        } else {
            self.parse_rel()
        }
    }

    fn parse_rel(&mut self) -> MathResult<Term> {
        let lhs = self.parse_add()?;
        match self.peek() {
            LTok::Eq => {
                self.next();
                let rhs = self.parse_add()?;
                Ok(Term::eq(Term::cnst("_infer_"), lhs, rhs))
            }
            LTok::Ne => {
                self.next();
                let rhs = self.parse_add()?;
                Ok(Term::app3(Term::cnst("Ne"), Term::cnst("_infer_"), lhs, rhs))
            }
            LTok::Lt => { self.next(); Ok(Term::app2(Term::cnst("LT"), lhs, self.parse_add()?)) }
            LTok::Le => { self.next(); Ok(Term::app2(Term::cnst("LE"), lhs, self.parse_add()?)) }
            LTok::Gt => { self.next(); Ok(Term::app2(Term::cnst("GT"), lhs, self.parse_add()?)) }
            LTok::Ge => { self.next(); Ok(Term::app2(Term::cnst("GE"), lhs, self.parse_add()?)) }
            _ => Ok(lhs),
        }
    }

    fn parse_add(&mut self) -> MathResult<Term> {
        let mut lhs = self.parse_mul()?;
        loop {
            match self.peek() {
                LTok::Plus => { self.next(); lhs = Term::app2(Term::cnst("Add"), lhs, self.parse_mul()?); }
                LTok::Minus => { self.next(); lhs = Term::app2(Term::cnst("Sub"), lhs, self.parse_mul()?); }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> MathResult<Term> {
        let mut lhs = self.parse_unary()?;
        loop {
            match self.peek() {
                LTok::Star => { self.next(); lhs = Term::app2(Term::cnst("Mul"), lhs, self.parse_unary()?); }
                LTok::Slash => { self.next(); lhs = Term::app2(Term::cnst("Div"), lhs, self.parse_unary()?); }
                LTok::Percent => { self.next(); lhs = Term::app2(Term::cnst("Nat.mod"), lhs, self.parse_unary()?); }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> MathResult<Term> {
        if matches!(self.peek(), LTok::Minus) {
            self.next();
            Ok(Term::app(Term::cnst("Neg"), self.parse_unary()?))
        } else {
            self.parse_pow()
        }
    }

    fn parse_pow(&mut self) -> MathResult<Term> {
        let base = self.parse_app()?;
        if matches!(self.peek(), LTok::Caret) {
            self.next();
            Ok(Term::app2(Term::cnst("Pow"), base, self.parse_unary()?))
        } else {
            Ok(base)
        }
    }

    fn can_start_atom(&self) -> bool {
        match self.peek() {
            LTok::Ident(_) | LTok::Nat(_) | LTok::Prop | LTok::Type | LTok::LParen | LTok::LAngle => true,
            LTok::LBracket => matches!(self.toks.get(self.pos + 1), Some(LTok::RBracket)),
            _ => false,
        }
    }

    fn parse_app(&mut self) -> MathResult<Term> {
        let mut head = self.parse_atom()?;
        while self.can_start_atom() {
            let arg = self.parse_atom()?;
            head = Term::app(head, arg);
        }
        Ok(head)
    }

    fn parse_atom(&mut self) -> MathResult<Term> {
        match self.next() {
            LTok::Prop => Ok(Term::Sort(0)),
            LTok::Type => {
                if let LTok::Nat(u) = *self.peek() {
                    self.next();
                    Ok(Term::Sort((u as u32) + 1))
                } else {
                    Ok(Term::Sort(1))
                }
            }
            LTok::Nat(n) => Ok(Term::NatLit(n)),
            LTok::Ident(s) => {
                if !self.bound.iter().any(|b| b == &s) {
                    if s == "true" {
                        return Ok(Term::Const("Bool.true".into()));
                    }
                    if s == "false" {
                        return Ok(Term::Const("Bool.false".into()));
                    }
                }
                if self.is_global(&s) {
                    Ok(Term::Const(s))
                } else {
                    Ok(Term::Var(s))
                }
            }
            LTok::LBracket => {
                if matches!(self.next(), LTok::RBracket) {
                    Ok(Term::Const("List.nil".into()))
                } else {
                    Err(MathError::Parse("Expected ']' for empty list literal '[]'.".into()))
                }
            }
            LTok::LParen => {
                let e = self.parse_term()?;
                if !matches!(self.next(), LTok::RParen) {
                    return Err(MathError::Parse("Unclosed '(' in Lean term.".into()));
                }
                Ok(e)
            }
            LTok::LAngle => {
                let mut items = Vec::new();
                if !matches!(self.peek(), LTok::RAngle) {
                    items.push(self.parse_term()?);
                    while matches!(self.peek(), LTok::Comma) {
                        self.next();
                        items.push(self.parse_term()?);
                    }
                }
                if !matches!(self.next(), LTok::RAngle) {
                    return Err(MathError::Parse("Unclosed '⟨' in anonymous constructor.".into()));
                }
                if items.is_empty() {
                    return Ok(Term::cnst("True.intro"));
                }
                let mut acc = items.pop().unwrap();
                while let Some(prev) = items.pop() {
                    acc = Term::app2(Term::cnst("Prod.mk"), prev, acc);
                }
                Ok(acc)
            }
            other => Err(MathError::Parse(format!("Unexpected Lean token {other:?} while parsing atom."))),
        }
    }
}

/// Parse a single Lean 4 term/proposition/type given local bound variables and known global definitions.
pub fn parse_lean_term(input: &str, locals: &[String], globals: &[String]) -> MathResult<Term> {
    let toks = tokenize_lean(input)?;
    let mut p = LParser::new(toks, globals.to_vec());
    p.bound.extend(locals.iter().cloned());
    let term = p.parse_term()?;
    if !matches!(p.peek(), LTok::Eof) {
        return Err(MathError::Parse(format!("Unexpected trailing Lean token {:?} in '{input}'.", p.peek())));
    }
    Ok(term)
}

/// Parse a multi-declaration Lean 4 script (`def`, `axiom`, `theorem`/`lemma`/`example` with term or `by ...` tactics, `#check`, `#eval`, `#print`).
pub fn parse_lean_script(script: &str, existing_globals: &[String]) -> MathResult<Vec<Decl>> {
    Ok(parse_lean_script_with_meta(script, existing_globals)?.0)
}

/// Parse a Lean 4 script while recording real Lean 4 preamble directives (`import`, `open`, `set_option`, `variable`, etc.).
pub fn parse_lean_script_with_meta(script: &str, existing_globals: &[String]) -> MathResult<(Vec<Decl>, LeanScriptMeta)> {
    let cleaned = strip_lean_comments(script);
    let (blocks, meta) = split_declarations_with_meta(&cleaned);
    let mut decls = Vec::new();
    let mut globals = existing_globals.to_vec();
    let mut section_vars: Vec<(String, Term)> = Vec::new();

    for blk in blocks {
        let trimmed = blk.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "__QMATH_END_SCOPE__" {
            section_vars.clear();
            continue;
        }
        if let Some(var_rest) = trimmed.strip_prefix("variable ") {
            let v_toks = tokenize_lean(var_rest.trim())?;
            let mut vp = LParser::new(v_toks, globals.clone());
            let parsed = vp.parse_binders(&[LTok::Eof])?;
            for (vn, vty) in parsed {
                section_vars.retain(|(k, _)| k != &vn);
                section_vars.push((vn, vty));
            }
            continue;
        }
        let decl = parse_single_decl(trimmed, &globals, &section_vars)?;
        match &decl {
            Decl::Axiom { name, .. } | Decl::Def { name, .. } | Decl::Theorem { name, .. }
                if !name.is_empty() && name != "_example" =>
            {
                globals.push(name.clone());
            }
            Decl::Inductive { name, ctors, .. } => {
                globals.push(name.clone());
                globals.push(format!("{name}.rec"));
                for (c, _) in ctors {
                    globals.push(format!("{name}.{c}"));
                }
            }
            Decl::Structure { name, fields, .. } => {
                globals.push(name.clone());
                globals.push(format!("{name}.mk"));
                for (f, _) in fields {
                    globals.push(format!("{name}.{f}"));
                }
            }
            _ => {}
        }
        decls.push(decl);
    }
    Ok((decls, meta))
}

fn strip_decl_modifiers(s: &str) -> &str {
    let mut cur = s.trim_start();
    loop {
        if let Some(r) = cur.strip_prefix("private ") {
            cur = r.trim_start();
        } else if let Some(r) = cur.strip_prefix("protected ") {
            cur = r.trim_start();
        } else if let Some(r) = cur.strip_prefix("noncomputable ") {
            cur = r.trim_start();
        } else {
            break cur;
        }
    }
}

fn split_declarations_with_meta(s: &str) -> (Vec<String>, LeanScriptMeta) {
    let starters = [
        "theorem ", "lemma ", "example ", "def ", "abbrev ", "axiom ",
        "inductive ", "structure ", "variable ", "#check ", "#eval ", "#reduce ", "#print ",
    ];
    let mut meta = LeanScriptMeta::default();
    let mut blocks = Vec::new();
    let mut cur = String::new();
    for line in s.lines() {
        let t = line.trim_start();
        let trimmed = t.trim_end();
        if let Some(rest) = trimmed.strip_prefix("import ") {
            if !cur.trim().is_empty() {
                blocks.push(cur);
                cur = String::new();
            }
            meta.imports.push(rest.trim().to_string());
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("open ") {
            if !cur.trim().is_empty() {
                blocks.push(cur);
                cur = String::new();
            }
            meta.opens.push(rest.trim().to_string());
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("set_option ") {
            if !cur.trim().is_empty() {
                blocks.push(cur);
                cur = String::new();
            }
            meta.options.push(rest.trim().to_string());
            continue;
        }
        if trimmed.starts_with("universe ")
            || trimmed == "section"
            || trimmed.starts_with("section ")
            || trimmed.starts_with("namespace ")
            || trimmed.starts_with("attribute ")
            || trimmed.starts_with("@[")
        {
            if !cur.trim().is_empty() {
                blocks.push(cur);
                cur = String::new();
            }
            meta.ignored_directives.push(trimmed.to_string());
            continue;
        }
        if trimmed == "end" || trimmed.starts_with("end ") {
            if !cur.trim().is_empty() {
                blocks.push(cur);
                cur = String::new();
            }
            blocks.push("__QMATH_END_SCOPE__".to_string());
            continue;
        }
        let unmod = strip_decl_modifiers(t);
        let starts_new = starters.iter().any(|st| unmod.starts_with(st));
        if starts_new && !cur.trim().is_empty() {
            blocks.push(cur);
            cur = String::new();
        }
        cur.push_str(line);
        cur.push('\n');
    }
    if !cur.trim().is_empty() {
        blocks.push(cur);
    }
    (blocks, meta)
}

fn prepend_section_vars(
    section_vars: &[(String, Term)],
    explicit_params: &mut Vec<(String, Term)>,
    used_terms: &[&Term],
) {
    if section_vars.is_empty() {
        return;
    }
    let mut fvs = std::collections::BTreeSet::new();
    for t in used_terms {
        fvs.extend(t.free_vars());
    }
    let mut prepended = Vec::new();
    for (vn, vty) in section_vars {
        if fvs.contains(vn) && !explicit_params.iter().any(|(pn, _)| pn == vn) {
            prepended.push((vn.clone(), vty.clone()));
        }
    }
    if !prepended.is_empty() {
        prepended.append(explicit_params);
        *explicit_params = prepended;
    }
}

fn parse_single_decl(block: &str, globals: &[String], section_vars: &[(String, Term)]) -> MathResult<Decl> {
    let trimmed = strip_decl_modifiers(block.trim());
    if let Some(rest) = trimmed.strip_prefix("#check ") {
        return Ok(Decl::Check(parse_lean_term(rest, &[], globals)?));
    }
    if let Some(rest) = trimmed.strip_prefix("#eval ") {
        return Ok(Decl::Eval(parse_lean_term(rest, &[], globals)?));
    }
    if let Some(rest) = trimmed.strip_prefix("#reduce ") {
        return Ok(Decl::Reduce(parse_lean_term(rest, &[], globals)?));
    }
    if let Some(rest) = trimmed.strip_prefix("#print ") {
        let r = rest.trim();
        if let Some(ax_name) = r.strip_prefix("axioms ").map(str::trim) {
            return Ok(Decl::PrintAxioms(ax_name.to_string()));
        }
        return Ok(Decl::Print(r.to_string()));
    }

    if trimmed.starts_with("inductive ") {
        return parse_inductive_decl(trimmed, globals);
    }
    if trimmed.starts_with("structure ") {
        return parse_structure_decl(trimmed, globals);
    }

    // Split `header := proof_or_body` (if present; axioms have no `:=`)
    let (header, body_opt) = if let Some((h, b)) = trimmed.split_once(":=") {
        (h.trim(), Some(b.trim()))
    } else {
        (trimmed, None)
    };

    let h_toks = tokenize_lean(header)?;
    let mut hp = LParser::new(h_toks, globals.to_vec());
    let kw = hp.next();

    let name = match kw {
        LTok::Example => "_example".to_string(),
        LTok::Theorem | LTok::Lemma | LTok::Def | LTok::Abbrev | LTok::Axiom => match hp.next() {
            LTok::Ident(n) => n,
            other => return Err(MathError::Parse(format!("Expected declaration name, got {other:?}."))),
        },
        other => return Err(MathError::Parse(format!("Expected theorem/lemma/example/def/abbrev/axiom/inductive/structure/#check/#eval/#reduce, got {other:?}."))),
    };

    let mut params = hp.parse_binders(&[LTok::Colon])?;
    if !matches!(hp.next(), LTok::Colon) {
        return Err(MathError::Parse(format!("Expected ':' before return type / goal in '{name}'.")));
    }
    let goal_ty = hp.parse_term()?;
    let mut all_param_names: Vec<String> = params.iter().map(|(n, _)| n.clone()).collect();
    for (vn, _) in section_vars {
        if !all_param_names.contains(vn) {
            all_param_names.push(vn.clone());
        }
    }

    match kw {
        LTok::Axiom => {
            prepend_section_vars(section_vars, &mut params, &[&goal_ty]);
            Ok(Decl::Axiom { name, params, ty: goal_ty })
        }
        LTok::Def | LTok::Abbrev => {
            let body_str = body_opt.ok_or_else(|| MathError::Parse(format!("def '{name}' requires ':= body'.")))?;
            let body = parse_lean_term(body_str, &all_param_names, globals)?;
            prepend_section_vars(section_vars, &mut params, &[&goal_ty, &body]);
            Ok(Decl::Def { name, params, ret_ty: goal_ty, body })
        }
        LTok::Theorem | LTok::Lemma | LTok::Example => {
            let proof_str = body_opt.ok_or_else(|| MathError::Parse(format!("theorem '{name}' requires ':= proof' or ':= by ...'.")))?;
            let proof = if let Some(after_by) = proof_str.strip_prefix("by").filter(|r| r.is_empty() || r.starts_with(char::is_whitespace)) {
                let tactics = split_tactics(after_by);
                prepend_section_vars(section_vars, &mut params, &[&goal_ty]);
                TheoremProof::Tactics(tactics)
            } else {
                let p_term = parse_lean_term(proof_str, &all_param_names, globals)?;
                prepend_section_vars(section_vars, &mut params, &[&goal_ty, &p_term]);
                TheoremProof::Term(p_term)
            };
            Ok(Decl::Theorem { name, params, goal: goal_ty, proof })
        }
        _ => unreachable!(),
    }
}

/// Split tactic script by `;` or newlines (preserving bracketed arguments like `rw [h1, h2]`),
/// and coalesce authentic multi-line Lean 4 `calc` blocks into `calc step1 | step2 | ...`.
pub fn split_tactics(raw: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for ch in raw.chars() {
        match ch {
            '(' | '[' | '{' => { depth += 1; cur.push(ch); }
            ')' | ']' | '}' => { depth -= 1; cur.push(ch); }
            ';' | '\n' if depth <= 0 => {
                let t = cur.trim().trim_start_matches('·').trim_start_matches('.').trim();
                if !t.is_empty() {
                    lines.push(t.to_string());
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let t = cur.trim().trim_start_matches('·').trim_start_matches('.').trim();
    if !t.is_empty() {
        lines.push(t.to_string());
    }

    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = &lines[i];
        if line == "calc" || (line.starts_with("calc ") && !line.contains('|')) {
            let mut steps = Vec::new();
            if let Some(first) = line.strip_prefix("calc ").map(str::trim).filter(|s| !s.is_empty()) {
                steps.push(first.to_string());
            } else if i + 1 < lines.len() && lines[i + 1].contains(":=") {
                i += 1;
                steps.push(lines[i].clone());
            }
            while i + 1 < lines.len() && lines[i + 1].starts_with("_ ") && lines[i + 1].contains(":=") {
                i += 1;
                steps.push(lines[i].clone());
            }
            if !steps.is_empty() {
                out.push(format!("calc {}", steps.join(" | ")));
            } else {
                out.push(line.clone());
            }
        } else {
            out.push(line.clone());
        }
        i += 1;
    }
    out
}

fn parse_inductive_decl(block: &str, globals: &[String]) -> MathResult<Decl> {
    let (header, body) = block
        .split_once("where")
        .ok_or_else(|| MathError::Parse("inductive declaration requires 'where' clause.".into()))?;
    let rest = header.trim().strip_prefix("inductive ").unwrap_or("").trim();
    let h_toks = tokenize_lean(rest)?;
    let mut hp = LParser::new(h_toks, globals.to_vec());
    let name = match hp.next() {
        LTok::Ident(n) => n,
        other => return Err(MathError::Parse(format!("Expected inductive type name, got {other:?}."))),
    };
    let params = hp.parse_binders(&[LTok::Colon, LTok::Eof])?;
    let mut local_globals = globals.to_vec();
    local_globals.push(name.clone());
    let param_names: Vec<String> = params.iter().map(|(n, _)| n.clone()).collect();

    let mut ctors = Vec::new();
    for raw_line in body.lines() {
        let t = raw_line.trim();
        if t.is_empty() {
            continue;
        }
        let item = t.strip_prefix('|').map(str::trim).unwrap_or(t);
        if item.is_empty() {
            continue;
        }
        if let Some((cname, cty_s)) = item.split_once(':') {
            let ty = parse_lean_term(cty_s.trim(), &param_names, &local_globals)?;
            ctors.push((cname.trim().to_string(), ty));
        } else {
            // Nullary constructor e.g. `| red` -> type is `Name` (applied to params)
            let mut ret = Term::cnst(&name);
            for (p, _) in &params {
                ret = Term::app(ret, Term::var(p));
            }
            ctors.push((item.to_string(), ret));
        }
    }
    Ok(Decl::Inductive { name, params, ctors })
}

fn parse_structure_decl(block: &str, globals: &[String]) -> MathResult<Decl> {
    let (header, body) = block
        .split_once("where")
        .ok_or_else(|| MathError::Parse("structure declaration requires 'where' clause.".into()))?;
    let rest = header.trim().strip_prefix("structure ").unwrap_or("").trim();
    let h_toks = tokenize_lean(rest)?;
    let mut hp = LParser::new(h_toks, globals.to_vec());
    let name = match hp.next() {
        LTok::Ident(n) => n,
        other => return Err(MathError::Parse(format!("Expected structure name, got {other:?}."))),
    };
    let params = hp.parse_binders(&[LTok::Colon, LTok::Eof])?;
    let param_names: Vec<String> = params.iter().map(|(n, _)| n.clone()).collect();

    let mut fields = Vec::new();
    for part in body.split(['\n', ';']) {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        let (fname, fty_s) = t
            .split_once(':')
            .ok_or_else(|| MathError::Parse(format!("structure '{name}' field '{t}' missing ': Type'.")))?;
        let ty = parse_lean_term(fty_s.trim(), &param_names, globals)?;
        fields.push((fname.trim().to_string(), ty));
    }
    if fields.is_empty() {
        return Err(MathError::Parse(format!("structure '{name}' must declare at least one field.")));
    }
    Ok(Decl::Structure { name, params, fields })
}
