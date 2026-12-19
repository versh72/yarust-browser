//! Small, closed subset of V8's BytecodeGenerator for the primitive expressions
//! used in the installed Mojo bindings. No global bindings, calls or host access.
//! Functions can use lexical locals, branches and bounded execution of loops.
use crate::snapshot::Primitive;
use crate::v8_ignition::{Bytecode, Error};

#[path = "webui_handler.rs"]
pub mod webui;

#[derive(Debug, PartialEq, Eq)]
pub enum CompileError {
    Syntax(usize),
    Limit,
    InvalidBytecode(Error),
}

pub struct Function {
    code: Bytecode<'static>,
    parameters: usize,
    registers: usize,
}

impl Function {
    pub fn bytes(&self) -> &[u8] {
        self.code.bytes()
    }
    pub fn parameter_count(&self) -> usize {
        self.parameters
    }
    pub fn register_count(&self) -> usize {
        self.registers
    }

    pub fn frame_size(&self) -> usize {
        1 + self.parameters + self.registers
    }

    pub fn call<'a>(&self, args: &[Primitive<'a>]) -> Result<Primitive<'a>, Error> {
        if self.frame_size() <= 8 {
            self.call_with_frame(args, &mut [Primitive::Undefined; 8])
        } else {
            self.call_with_frame(args, &mut vec![Primitive::Undefined; self.frame_size()])
        }
    }

    /// Reuse storage between calls. No slots outside the active frame are touched.
    pub fn call_with_frame<'a>(
        &self,
        args: &[Primitive<'a>],
        frame: &mut [Primitive<'a>],
    ) -> Result<Primitive<'a>, Error> {
        let frame = frame
            .get_mut(..self.frame_size())
            .ok_or(Error::FrameTooSmall)?;
        let (params, locals) = frame.split_at_mut(self.parameters + 1);
        let count = args.len().min(self.parameters);
        params[0] = Primitive::Undefined;
        params[1 + count..].fill(Primitive::Undefined);
        params[1..1 + count].copy_from_slice(&args[..count]);
        // JumpLoop can revisit the same instructions even on constant inputs.
        self.code.run(&[], params, locals, 1_000_000)
    }
}

enum Expr {
    Register(u8),
    Smi(i32),
    Null,
    Boolean(bool),
    Unary(u8, Box<Expr>),
    Logical(bool, Box<Expr>, Box<Expr>),
    Conditional(Box<Expr>, Box<Expr>, Box<Expr>),
    Binary(u8, Box<Expr>, Box<Expr>),
}

struct Parser<'s> {
    source: &'s str,
    pos: usize,
    parameters: Vec<&'s str>,
    locals: Vec<(&'s str, bool)>,
    remaining: usize,
}

fn name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || matches!(b, b'_' | b'$')
}

fn reserved(name: &str) -> bool {
    matches!(
        name,
        "arguments"
            | "eval"
            | "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "implements"
            | "import"
            | "in"
            | "instanceof"
            | "interface"
            | "let"
            | "new"
            | "null"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "static"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
    )
}

impl<'s> Parser<'s> {
    fn tail(&self) -> &'s str {
        &self.source[self.pos..]
    }
    fn skip(&mut self) {
        self.pos += self
            .tail()
            .bytes()
            .take_while(|c| matches!(c, b' ' | 9..=13))
            .count();
    }
    fn take(&mut self, pattern: &str) -> bool {
        self.skip();
        if self.tail().starts_with(pattern) {
            self.pos += pattern.len();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, pattern: &str) -> Result<(), CompileError> {
        if self.take(pattern) {
            Ok(())
        } else {
            Err(CompileError::Syntax(self.pos))
        }
    }
    fn identifier(&mut self) -> Result<&'s str, CompileError> {
        self.skip();
        let name = self.tail();
        if !name.bytes().next().is_some_and(name_start) {
            return Err(CompileError::Syntax(self.pos));
        }
        let len = name
            .bytes()
            .take_while(|&b| name_start(b) || b.is_ascii_digit())
            .count();
        self.pos += len;
        Ok(&name[..len])
    }

    fn keyword(&mut self, word: &str) -> bool {
        let pos = self.pos;
        if self.identifier() == Ok(word) {
            true
        } else {
            self.pos = pos;
            false
        }
    }

    fn register(&self, name: &str) -> Option<(u8, bool)> {
        if let Some(i) = self.parameters.iter().position(|&s| s == name) {
            return Some((3 + i as u8, true));
        }
        self.locals
            .iter()
            .enumerate()
            .find_map(|(i, &(s, writable))| (s == name).then_some((0xf9 - i as u8, writable)))
    }

    fn declarations(&mut self, g: &mut Generator) -> Result<bool, CompileError> {
        let writable = self.keyword("let");
        if !writable && !self.keyword("const") {
            return Ok(false);
        }
        loop {
            let name = self.identifier()?;
            // Deliberately reject shadowing until temporal dead zones are supported.
            if reserved(name) || self.register(name).is_some() {
                return Err(CompileError::Syntax(self.pos));
            }
            self.expect("=")?;
            let init = self.expression(-2)?;
            let slot = self.locals.len();
            g.store((0xf9 - slot as u8, init), slot);
            self.locals.push((name, writable));
            g.registers = g.registers.max(self.locals.len());
            if !self.take(",") {
                return Ok(true);
            }
        }
    }

    fn update(&mut self) -> Result<(u8, Expr), CompileError> {
        let name = self.identifier()?;
        let Some((reg, true)) = self.register(name) else {
            return Err(CompileError::Syntax(self.pos));
        };
        let before = self.pos;
        self.skip();
        let value = if self.tail().starts_with("++") || self.tail().starts_with("--") {
            if self.source[before..self.pos].contains(['\r', '\n']) {
                return Err(CompileError::Syntax(before));
            }
            self.remaining = self.remaining.checked_sub(1).ok_or(CompileError::Limit)?;
            let op = if self.tail().starts_with("++") {
                0x5b
            } else {
                0x5c
            };
            self.pos += 2;
            Expr::Unary(op, Box::new(Expr::Register(reg)))
        } else if self.take("=") {
            self.expression(-2)?
        } else {
            let op = [
                "+=", "-=", "*=", "/=", "%=", "**=", "|=", "^=", "&=", "<<=", ">>=", ">>>=",
            ]
            .iter()
            .position(|s| self.take(s))
            .ok_or(CompileError::Syntax(self.pos))?;
            Expr::Binary(
                0x42 + op as u8,
                Box::new(Expr::Register(reg)),
                Box::new(self.expression(-2)?),
            )
        };
        Ok((reg, value))
    }

    fn block(&mut self, g: &mut Generator, depth: usize) -> Result<bool, CompileError> {
        self.expect("{")?;
        let base = self.locals.len();
        let mut returned = false;
        while !self.take("}") {
            if returned {
                return Err(CompileError::Syntax(self.pos));
            }
            returned = self.statement(g, depth, true)?;
        }
        self.locals.truncate(base);
        Ok(returned)
    }

    fn statement(
        &mut self,
        g: &mut Generator,
        depth: usize,
        allow_decl: bool,
    ) -> Result<bool, CompileError> {
        if depth >= 24 {
            return Err(CompileError::Limit);
        }
        self.skip();
        if self.tail().starts_with('{') {
            return self.block(g, depth + 1);
        }
        if self.keyword("if") {
            self.expect("(")?;
            g.emit(&self.expression(-2)?, self.locals.len());
            self.expect(")")?;
            let otherwise = g.jump(0xa6);
            self.statement(g, depth + 1, false)?;
            if self.keyword("else") {
                let end = g.jump(0x98);
                g.bind(otherwise);
                self.statement(g, depth + 1, false)?;
                g.bind(end);
            } else {
                g.bind(otherwise);
            }
            return Ok(false);
        }
        let is_for = self.keyword("for");
        if is_for || self.keyword("while") {
            let base = self.locals.len();
            self.expect("(")?;
            if is_for && !self.take(";") {
                if !self.declarations(g)? {
                    g.store(self.update()?, base);
                }
                self.expect(";")?;
            }
            let start = g.code.len();
            g.emit(&self.expression(-2)?, self.locals.len());
            let end = g.jump(0xa6);
            let mut step = None;
            if is_for {
                self.expect(";")?;
                self.skip();
                if !self.tail().starts_with(')') {
                    step = Some(self.update()?);
                }
            }
            self.expect(")")?;
            self.statement(g, depth + 1, false)?;
            if let Some(update) = step {
                g.store(update, self.locals.len());
            }
            // Displacements are relative to the opcode following the Wide prefix.
            let delta = u16::try_from(g.code.len() + 1 - start).map_err(|_| CompileError::Limit)?;
            g.code.extend([0, 0x97]);
            g.code.extend(delta.to_le_bytes());
            g.code.extend([0; 4]);
            g.bind(end);
            self.locals.truncate(base);
            return Ok(false);
        }
        let returned = self.keyword("return");
        if returned {
            let after = self.pos;
            self.skip();
            if self.source[after..self.pos].contains(['\r', '\n']) {
                return Err(CompileError::Syntax(after));
            }
            if self.tail().starts_with([';', '}']) {
                g.code.push(0x0e);
            } else {
                g.emit(&self.expression(-2)?, self.locals.len());
            }
            g.code.push(0xb9);
        } else if !allow_decl || !self.declarations(g)? {
            g.store(self.update()?, self.locals.len());
        }
        if !self.take(";") && !self.tail().starts_with('}') {
            return Err(CompileError::Syntax(self.pos));
        }
        Ok(returned)
    }

    fn expression(&mut self, min_prec: i8) -> Result<Expr, CompileError> {
        self.remaining = self.remaining.checked_sub(1).ok_or(CompileError::Limit)?;
        self.skip();
        let grouped = self.tail().starts_with('(');
        if self.tail().starts_with("++") || self.tail().starts_with("--") {
            return Err(CompileError::Syntax(self.pos));
        }
        let mut left = if self.take("(") {
            let inner = self.expression(-2)?;
            self.expect(")")?;
            inner
        } else if let Some(op) = match self.tail().as_bytes().first() {
            Some(b'!') => Some(0x5f),
            Some(b'~') => Some(0x5e),
            Some(b'-') => Some(0x5d),
            Some(b'+') => Some(0x80),
            _ => None,
        } {
            self.pos += 1;
            Expr::Unary(op, Box::new(self.expression(10)?))
        } else if self
            .tail()
            .bytes()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
        {
            let len = self.tail().bytes().take_while(u8::is_ascii_digit).count();
            if len > 1 && self.tail().starts_with('0') {
                return Err(CompileError::Syntax(self.pos));
            }
            let value = self.tail()[..len]
                .parse::<i32>()
                .map_err(|_| CompileError::Limit)?;
            if value > 0x3fff_ffff {
                return Err(CompileError::Limit);
            }
            self.pos += len;
            Expr::Smi(value)
        } else {
            let start = self.pos;
            match self.identifier()? {
                "null" => Expr::Null,
                "true" => Expr::Boolean(true),
                "false" => Expr::Boolean(false),
                "typeof" => Expr::Unary(0x61, Box::new(self.expression(10)?)),
                "void" => Expr::Unary(0x0e, Box::new(self.expression(10)?)),
                name => {
                    let (reg, _) = self.register(name).ok_or(CompileError::Syntax(start))?;
                    Expr::Register(reg)
                }
            }
        };
        // Longest match first, then precedence. Unsupported tokens remain
        // unconsumed so the enclosing statement reports a syntax error.
        const OPERATORS: &[(&str, i8, u8)] = &[
            ("||", -1, 0xa5),
            ("&&", 0, 0xa6),
            ("!=", 4, 0x77),
            ("!==", 4, 0x78),
            ("===", 4, 0x78),
            ("==", 4, 0x77),
            (">>>", 6, 0x4d),
            (">>", 6, 0x4c),
            ("<<", 6, 0x4b),
            ("<=", 5, 0x7b),
            (">=", 5, 0x7c),
            ("<", 5, 0x79),
            (">", 5, 0x7a),
            ("|", 1, 0x48),
            ("^", 2, 0x49),
            ("&", 3, 0x4a),
            ("+", 7, 0x42),
            ("-", 7, 0x43),
            ("*", 8, 0x44),
            ("/", 8, 0x45),
            ("%", 8, 0x46),
            ("**", 9, 0x47),
        ];
        loop {
            self.skip();
            if self.tail().starts_with("++") || self.tail().starts_with("--") {
                return Err(CompileError::Syntax(self.pos));
            }
            let Some(&(sym, prec, opcode)) = OPERATORS
                .iter()
                .filter(|(s, _, _)| self.tail().starts_with(s))
                .max_by_key(|(s, _, _)| s.len())
            else {
                break;
            };
            if prec < min_prec {
                break;
            }
            if sym == "**" && !grouped && matches!(left, Expr::Unary(..)) {
                return Err(CompileError::Syntax(self.pos));
            }
            self.pos += sym.len();
            let right = self.expression(if sym == "**" { prec } else { prec + 1 })?;
            left = match sym {
                "||" | "&&" => Expr::Logical(sym == "||", Box::new(left), Box::new(right)),
                "!=" | "!==" => Expr::Unary(
                    0x60,
                    Box::new(Expr::Binary(opcode, Box::new(left), Box::new(right))),
                ),
                _ => Expr::Binary(opcode, Box::new(left), Box::new(right)),
            };
        }
        if min_prec == -2 && self.take("?") {
            let yes = self.expression(-2)?;
            self.expect(":")?;
            let no = self.expression(-2)?;
            left = Expr::Conditional(Box::new(left), Box::new(yes), Box::new(no));
        }
        Ok(left)
    }
}

struct Generator {
    code: Vec<u8>,
    registers: usize,
}

impl Generator {
    fn store(&mut self, (reg, value): (u8, Expr), temp: usize) {
        self.emit(&value, temp);
        self.code.extend([0x1a, reg]);
    }

    // Reserve a wide displacement. Each branch consumes part of the 96-node budget.
    fn jump(&mut self, opcode: u8) -> usize {
        self.code.extend([0, opcode, 0, 0]);
        self.code.len() - 3
    }

    fn bind(&mut self, pc: usize) {
        let delta = u16::try_from(self.code.len() - pc).expect("bounded expression");
        self.code[pc + 1..pc + 3].copy_from_slice(&delta.to_le_bytes());
    }

    fn emit(&mut self, expr: &Expr, temp: usize) {
        match expr {
            Expr::Register(reg) => self.code.extend([0x0b, *reg]),
            Expr::Boolean(b) => self.code.push(if *b { 0x11 } else { 0x12 }),
            Expr::Null => self.code.push(0x0f),
            Expr::Smi(0) => self.code.push(0x0c),
            Expr::Smi(n) => self.immediate(0x0d, *n),
            Expr::Unary(op, arg) => {
                self.emit(arg, temp);
                self.code.push(*op);
                if matches!(op, 0x5b..=0x5e | 0x61 | 0x80) {
                    self.code.push(0)
                }
            }
            Expr::Logical(is_or, l, r) => {
                self.emit(l, temp);
                let end = self.jump(if *is_or { 0xa5 } else { 0xa6 });
                self.emit(r, temp);
                self.bind(end);
            }
            Expr::Conditional(cond, yes, no) => {
                self.emit(cond, temp);
                let otherwise = self.jump(0xa6);
                self.emit(yes, temp);
                let end = self.jump(0x98);
                self.bind(otherwise);
                self.emit(no, temp);
                self.bind(end);
            }
            Expr::Binary(op, l, r) => {
                // As in VisitArithmeticExpression, keep the left value live
                // while evaluating the right into the accumulator.
                if matches!(op, 0x77 | 0x78)
                    && (matches!(**l, Expr::Null) || matches!(**r, Expr::Null))
                {
                    self.emit(if matches!(**l, Expr::Null) { r } else { l }, temp);
                    self.code.push(if *op == 0x77 { 0x1f } else { 0x20 });
                    return;
                }
                if let Expr::Smi(n) = **r {
                    if *op <= 0x4d {
                        self.emit(l, temp);
                        self.immediate(*op - 0x42 + 0x4f, n);
                        self.code.push(0); // Embedded feedback, initially uninitialized.
                        return;
                    }
                }
                let (reg, next_temp) = if let Expr::Register(reg) = **l {
                    (reg, temp)
                } else {
                    self.emit(l, temp);
                    self.registers = self.registers.max(temp + 1);
                    let reg = 0xf9 - temp as u8;
                    if temp < 16 {
                        self.code.push(0xd5 - temp as u8)
                    } else {
                        self.code.extend([0x1a, reg])
                    }
                    (reg, temp + 1)
                };
                self.emit(r, next_temp);
                self.code.extend([*op, reg, 0]);
            }
        }
    }

    fn immediate(&mut self, op: u8, value: i32) {
        if let Ok(n) = i8::try_from(value) {
            self.code.extend([op, n as u8])
        } else if let Ok(n) = i16::try_from(value) {
            self.code.extend([0, op]);
            self.code.extend(n.to_le_bytes());
        } else {
            self.code.extend([1, op]);
            self.code.extend(value.to_le_bytes());
        }
    }
}

pub fn compile(source: &str) -> Result<Function, CompileError> {
    // Bound nesting, register indexes and recursive destruction of the AST.
    if source.len() > 8192 {
        return Err(CompileError::Limit);
    }
    let mut p = Parser {
        source,
        pos: 0,
        parameters: Vec::new(),
        locals: Vec::new(),
        remaining: 96,
    };
    p.expect("function")?;
    if source
        .as_bytes()
        .get(p.pos)
        .is_some_and(|&c| name_start(c) || c.is_ascii_digit())
    {
        return Err(CompileError::Syntax(p.pos));
    }
    p.skip();
    if !p.tail().starts_with('(') && reserved(p.identifier()?) {
        return Err(CompileError::Syntax(p.pos));
    }
    p.expect("(")?;
    if !p.take(")") {
        loop {
            if p.parameters.len() >= 125 {
                return Err(CompileError::Limit);
            }
            let name = p.identifier()?;
            if reserved(name) || p.parameters.contains(&name) {
                return Err(CompileError::Syntax(p.pos));
            }
            p.parameters.push(name);
            if p.take(")") {
                break;
            }
            p.expect(",")?;
        }
    }
    let mut g = Generator {
        code: Vec::new(),
        registers: 0,
    };
    if !p.block(&mut g, 0)? {
        g.code.extend([0x0e, 0xb9]);
    }
    p.skip();
    if !p.tail().is_empty() {
        return Err(CompileError::Syntax(p.pos));
    }
    let code = Bytecode::from_vec(g.code).map_err(CompileError::InvalidBytecode)?;
    Ok(Function {
        code,
        parameters: p.parameters.len(),
        registers: g.registers,
    })
}
