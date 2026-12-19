//! V8 Ignition bytecode for the observed Windows x64 build.
//! Operates on a BytecodeArray's payload, not on serialized heap bytes.
use crate::snapshot::Primitive::{self, *};
use std::borrow::Cow;

#[path = "v8_opcodes.rs"]
mod opcodes;
pub use opcodes::OPCODES;

#[path = "v8_operators.rs"]
mod operators;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Truncated(usize),
    InvalidOpcode(usize),
    InvalidRegister(i32),
    InvalidConstant(u32),
    InvalidBranch(usize),
    Unsupported { pc: usize, opcode: u8 },
    ExpectedBoolean,
    StringConversion,
    StepLimit,
    FrameTooSmall,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instruction<'a> {
    /// Offset after the optional prefix. Branch displacements use this base.
    pub pc: usize,
    pub next: usize,
    pub opcode: u8,
    pub scale: usize,
    pub debug: bool,
    pub operands: &'a [u8],
}

/// browser.dll 26.11.2.1267, RVA 0x5032dbb..0x5032e67.
pub fn decode(bytes: &[u8], start: usize) -> Result<Instruction<'_>, Error> {
    let first = *bytes.get(start).ok_or(Error::Truncated(start))?;
    let (pc, scale, debug) = if first <= 3 {
        (start + 1, [2, 4, 2, 4][first as usize], first >= 2)
    } else {
        (start, 1, false)
    };
    let opcode = *bytes.get(pc).ok_or(Error::Truncated(start))?;
    if !(4..0xd6).contains(&opcode) {
        return Err(Error::InvalidOpcode(pc));
    }
    let len = OPCODES[opcode as usize].1[scale >> 1] as usize;
    let next = pc + len;
    let operands = bytes.get(pc + 1..next).ok_or(Error::Truncated(start))?;
    Ok(Instruction {
        pc,
        next,
        opcode,
        scale,
        debug,
        operands,
    })
}

impl Instruction<'_> {
    // Only for leading scalable operands. Embedded feedback has its own width.
    fn unsigned(&self, index: usize) -> Result<u32, Error> {
        let start = index * self.scale;
        let mut bytes = [0; 4];
        bytes[..self.scale].copy_from_slice(
            self.operands
                .get(start..start + self.scale)
                .ok_or(Error::Truncated(self.pc))?,
        );
        Ok(u32::from_le_bytes(bytes))
    }
    fn signed(&self, index: usize) -> Result<i32, Error> {
        let shift = 32 - self.scale * 8;
        Ok(((self.unsigned(index)? << shift) as i32) >> shift)
    }
}

/// One bit per byte, so a branch cannot target a prefix's opcode or an operand.
pub struct Bytecode<'a> {
    bytes: Cow<'a, [u8]>,
    starts: Box<[u8]>,
}

impl<'a> Bytecode<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        Self::validate(Cow::Borrowed(bytes))
    }

    pub(crate) fn from_vec(bytes: Vec<u8>) -> Result<Bytecode<'static>, Error> {
        Bytecode::validate(Cow::Owned(bytes))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn validate(bytes: Cow<'a, [u8]>) -> Result<Self, Error> {
        let mut starts = vec![0u8; bytes.len().div_ceil(8)];
        let mut pc = 0;
        while pc < bytes.len() {
            starts[pc / 8] |= 1 << (pc % 8);
            pc = decode(&bytes, pc)?.next;
        }
        Ok(Self {
            bytes,
            starts: starts.into_boxed_slice(),
        })
    }

    fn destination(&self, pc: usize, delta: u32, backwards: bool) -> Result<usize, Error> {
        let dst = if backwards {
            pc.checked_sub(delta as usize)
        } else {
            pc.checked_add(delta as usize)
        }
        .ok_or(Error::InvalidBranch(pc))?;
        if dst >= self.bytes.len() || self.starts[dst / 8] & (1 << (dst % 8)) == 0 {
            return Err(Error::InvalidBranch(pc));
        }
        Ok(dst)
    }

    /// The caller supplies the receiver at parameters[0], followed by formal
    /// arguments (including any missing ones padded with undefined).
    /// Parameter slots may be reassigned. Locals are initialized on each call.
    pub fn run<'v>(
        &self,
        constants: &[Primitive<'v>],
        parameters: &mut [Primitive<'v>],
        locals: &mut [Primitive<'v>],
        step_limit: usize,
    ) -> Result<Primitive<'v>, Error> {
        locals.fill(Undefined);
        let mut frame = Frame { parameters, locals };
        let constant = |index: u32| {
            constants
                .get(index as usize)
                .copied()
                .ok_or(Error::InvalidConstant(index))
        };
        let mut pc = 0;
        let mut acc = Undefined;
        for _ in 0..step_limit {
            let ins = decode(&self.bytes, pc)?;
            let op = ins.opcode;
            let unsupported = Error::Unsupported { pc, opcode: op };
            if ins.debug {
                return Err(unsupported);
            }
            pc = ins.next;
            match op {
                0x0b => acc = *frame.slot(ins.signed(0)?)?,
                0x0c => acc = Number(0.0),
                0x0d => acc = Number(f64::from(ins.signed(0)?)),
                0x0e => acc = Undefined,
                0x0f => acc = Null,
                0x11 | 0x12 => acc = Boolean(op == 0x11),
                0x13 => acc = constant(ins.unsigned(0)?)?,
                0x1a => *frame.slot(ins.signed(0)?)? = acc,
                0x1b => {
                    let value = *frame.slot(ins.signed(0)?)?;
                    *frame.slot(ins.signed(1)?)? = value;
                }
                0x1f => acc = Boolean(matches!(acc, Null | Undefined)),
                0x20 => acc = Boolean(acc == Null),
                0x21 => acc = Boolean(acc == Undefined),
                0x42..=0x4d => acc = operators::binary(op, *frame.slot(ins.signed(0)?)?, acc)?,
                0x4f..=0x5a => {
                    acc =
                        operators::binary(op - 0x4f + 0x42, acc, Number(f64::from(ins.signed(0)?)))?
                }
                0x5b..=0x61 | 0x80 | 0x81 | 0x84 => acc = operators::unary(op, acc)?,
                0x77..=0x7c => {
                    acc = Boolean(operators::compare(op, *frame.slot(ins.signed(0)?)?, acc))
                }
                0x97 => {
                    pc = self.destination(ins.pc, ins.unsigned(0)?, true)?;
                    acc = Undefined;
                }
                0x98..=0xa1 | 0xa3..=0xae => {
                    if operators::branch(op, acc)? {
                        let operand = ins.unsigned(0)?;
                        let delta = if (0x99..=0xa4).contains(&op) {
                            match constant(operand)? {
                                Number(n)
                                    if n >= 0.0 && n <= i32::MAX as f64 && n.fract() == 0.0 =>
                                {
                                    n as u32
                                }
                                _ => return Err(Error::InvalidConstant(operand)),
                            }
                        } else {
                            operand
                        };
                        pc = self.destination(ins.pc, delta, false)?;
                    }
                }
                0xb9 => return Ok(acc),
                // ShortStarHandler: RVA 0x5f22c18 stores to [fp+opcode*8-0x6e0].
                0xc6..=0xd5 => *frame.slot(i32::from(op) - 0x6e0 / 8)? = acc,
                _ => return Err(unsupported),
            }
        }
        Err(Error::StepLimit)
    }
}

struct Frame<'r, 'v> {
    parameters: &'r mut [Primitive<'v>],
    locals: &'r mut [Primitive<'v>],
}

impl<'v> Frame<'_, 'v> {
    fn slot(&mut self, reg: i32) -> Result<&mut Primitive<'v>, Error> {
        match reg {
            2.. => self.parameters.get_mut((reg - 2) as usize),
            ..=-7 => self.locals.get_mut((-7 - reg) as usize),
            _ => None,
        }
        .ok_or(Error::InvalidRegister(reg))
    }
}
