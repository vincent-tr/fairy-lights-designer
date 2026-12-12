use crate::vm::{executable::OpCode, i24::i24};

use super::{CodeGen, Updateable};
use anyhow::{Context, Result};

/// One written-out call. Every 'return' inside it jumps to the end of the
/// body, which is the only thing a call stack would otherwise be needed for.
pub struct ReturnManager {
    results: Vec<u8>,
    jumps_to_end: Vec<Updateable>,
}

impl ReturnManager {
    fn begin(results: Vec<u8>) -> Self {
        Self {
            results,
            jumps_to_end: Vec::new(),
        }
    }

    fn emit_return(&mut self, code: &mut CodeGen) {
        // emit dummy jump for now
        let updateable = code.emit(OpCode::Jump {
            relative_offset: i24::ZERO,
        });

        self.jumps_to_end.push(updateable);
    }

    fn end(self, code: &mut CodeGen) -> Result<()> {
        let label_end = code.current_index();

        for jump in self.jumps_to_end {
            jump.update_jump(code, jump.compute_relative_offset(label_end).try_into()?)?;
        }

        Ok(())
    }
}

pub struct ReturnManagerStack {
    stack: Vec<ReturnManager>,
}

impl ReturnManagerStack {
    pub fn new() -> Self {
        Self { stack: Vec::new() }
    }

    pub fn end(self) -> Result<()> {
        if !self.stack.is_empty() {
            return Err(anyhow::anyhow!("ReturnManagerStack not empty"));
        }

        Ok(())
    }

    pub fn begin_call(&mut self, results: Vec<u8>) {
        self.stack.push(ReturnManager::begin(results));
    }

    pub fn end_call(&mut self, code: &mut CodeGen) -> Result<()> {
        let manager = self
            .stack
            .pop()
            .context("end_call called without begin_call")?;

        manager.end(code)
    }

    /// The variables the current call writes its answer to.
    pub fn results(&self) -> Result<Vec<u8>> {
        let current = self
            .stack
            .last()
            .context("'return' outside of a function")?;

        Ok(current.results.clone())
    }

    pub fn emit_return(&mut self, code: &mut CodeGen) -> Result<()> {
        let current = self
            .stack
            .last_mut()
            .context("'return' outside of a function")?;

        current.emit_return(code);

        Ok(())
    }
}
