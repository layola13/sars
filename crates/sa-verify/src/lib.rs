pub mod bounds;
pub mod capability;
pub mod cfg;
pub mod mask;
pub mod merge;
pub mod regstate;
pub mod report;
pub mod runtime_mask;
pub mod rules;
pub mod state;

#[cfg(test)]
mod tests;

use sa_ir::{
    CapPrefix, Diagnostic, Function, Instruction, InstructionKind, Operand, PrimType, Program,
    SourceLoc, Trap,
};
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;

use regstate::CapabilityState;
use state::{reg_flag, FnState, RegKind, RegState, RegStateBackend};

#[derive(Debug, Clone)]
pub struct VerifyOptions {
    pub max_gas: u64,
    pub check_leaks: bool,
    pub check_capabilities: bool,
    pub check_phi: bool,
    pub use_regstate: bool,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            max_gas: 100_000_000,
            check_leaks: true,
            check_capabilities: true,
            check_phi: true,
            use_regstate: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct VerifyReport {
    pub gas_used: u64,
    pub functions_checked: usize,
    pub instructions_checked: usize,
    pub warnings: Vec<Diagnostic>,
}

#[derive(Debug, Default)]
pub struct DiagSink {
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
}

impl DiagSink {
    fn key(diagnostic: &Diagnostic) -> (Trap, String, u32) {
        (diagnostic.trap, diagnostic.message.clone(), diagnostic.loc.line)
    }

    pub fn push_error(&mut self, diagnostic: Diagnostic) {
        let key = Self::key(&diagnostic);
        if !self.errors.iter().any(|existing| Self::key(existing) == key) {
            self.errors.push(diagnostic);
        }
    }

    pub fn push_warning(&mut self, diagnostic: Diagnostic) {
        let key = Self::key(&diagnostic);
        if !self.warnings.iter().any(|existing| Self::key(existing) == key) {
            self.warnings.push(diagnostic);
        }
    }
}

fn gas_total<'a>(functions: impl Iterator<Item = &'a Function>) -> u64 {
    functions
        .flat_map(|function| function.all_instructions())
        .map(|instruction| instruction.gas_cost())
        .sum()
}

fn check_gas(used: u64, function: &Function, opts: &VerifyOptions, sink: &mut DiagSink) {
    if used <= opts.max_gas {
        return;
    }
    let diagnostic = Diagnostic::new(
        Trap::GasExceeded,
        format!("gas budget exceeded: used {used} > limit {}", opts.max_gas),
        function.loc.clone(),
    )
    .in_function(function.name())
    .with_hint("raise VerifyOptions::max_gas or reduce the instruction count");
    sink.push_error(diagnostic);
}

fn initial_state<S: RegStateBackend>(function: &Function) -> S {
    let mut state = S::default();
    for param in &function.sig.params {
        state.set(&param.name, RegState::Owned { kind: RegKind::Param });
        if param.cap == CapPrefix::Borrow {
            state.borrow_params_insert(&param.name);
        }
        if param.cap == CapPrefix::Raw {
            // sci verify_body.zig param seeding: a raw parameter carries
            // no ownership, flagged regFlagRawPointer (B9 batch A).
            state.flag_set(&param.name, reg_flag::RAW_PTR);
        }
    }
    for local in &function.locals {
        if state.state_of(local) == RegState::Undefined {
            state.set(local, RegState::Owned { kind: RegKind::Value });
        }
    }
    state
}

/// B9 batch D (a): sci `computeFunctionConsumedRegs` is a purely
/// syntactic whole-body pre-scan: a register appearing as the operand
/// of a move/release, as an assign source, as a return / try /
/// early-return value, or as a move-prefixed call argument ANYWHERE in
/// the body counts as consumed-in-function, regardless of control
/// flow. Batch A recorded the set only along executed transfer paths,
/// so a register consumed on one branch and merely live at another
/// branch's return was reported (rosetta 09 state, 46 opt, 179
/// lhs/rhs, 81 idx). Seed the set syntactically at function entry.
fn seed_consumed_in_function<S: RegStateBackend>(function: &Function, state: &mut S) {
    fn mark<S: RegStateBackend>(state: &mut S, op: &Operand) {
        if let Operand::Reg(name) = op {
            state.consumed_mark(name);
        }
    }
    for block in &function.blocks {
        for ins in &block.instrs {
            match &ins.kind {
                InstructionKind::Move { src } => mark(state, src),
                InstructionKind::Release { reg } => state.consumed_mark(reg),
                InstructionKind::Assign { src } => mark(state, src),
                InstructionKind::Try { src } => mark(state, src),
                InstructionKind::Return { value } | InstructionKind::EarlyReturn { value } => {
                    if let Some(op) = value {
                        mark(state, op);
                    }
                }
                InstructionKind::Call { args, .. } | InstructionKind::CallIndirect { args, .. } => {
                    for arg in args {
                        if arg.cap == CapPrefix::Move {
                            mark(state, &arg.value);
                        }
                    }
                }
                _ => {}
            }
            mark_caret_consumed(state, &ins.raw);
        }
    }
}

fn mark_caret_consumed<S: RegStateBackend>(state: &mut S, raw: &str) {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'^' {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
            end += 1;
        }
        if end > start {
            state.consumed_mark(&raw[start..end]);
        }
        i = start;
    }
}

/// B9 batch D (b): sci's `fatal_terminated` is set by a panic-ending
/// block and cleared at the next label; it survives to the
/// function-end exit scan exactly when the function's LAST block in
/// source order contains a panic.
fn function_fatal_terminated(function: &Function) -> bool {
    function
        .blocks
        .last()
        .map(|block| {
            block
                .instrs
                .iter()
                .any(|ins| matches!(ins.kind, InstructionKind::Panic { .. }))
        })
        .unwrap_or(false)
}

/// B9 batch D (c): static interior-pointer parentage, mirroring sci's
/// attachInteriorChild (armPtrAdd / armLoad / armTake): a ptr_add, a
/// pointer-typed load, or a take whose source is borrow-derived (a
/// borrow parameter, a borrow view, or an interior pointer itself)
/// links its result under the source. First definition wins.
fn compute_interior_parents(function: &Function) -> HashMap<String, String> {
    fn link(
        parents: &mut HashMap<String, String>,
        derived: &mut HashSet<String>,
        ins: &Instruction,
        base: &Operand,
    ) {
        if let Operand::Reg(name) = base {
            if derived.contains(name) {
                for dest in ins.all_dests() {
                    parents
                        .entry(dest.to_string())
                        .or_insert_with(|| name.clone());
                    derived.insert(dest.to_string());
                }
            }
        }
    }
    let mut derived: HashSet<String> = HashSet::new();
    for param in &function.sig.params {
        if param.cap == CapPrefix::Borrow {
            derived.insert(param.name.clone());
        }
    }
    let mut parents: HashMap<String, String> = HashMap::new();
    for block in &function.blocks {
        for ins in &block.instrs {
            match &ins.kind {
                InstructionKind::Borrow { .. } | InstructionKind::AssumeBorrow { .. } => {
                    for dest in ins.all_dests() {
                        derived.insert(dest.to_string());
                    }
                }
                InstructionKind::PtrAdd { base, .. } => link(&mut parents, &mut derived, ins, base),
                InstructionKind::Load { addr } if ins.ty == Some(PrimType::Ptr) => {
                    link(&mut parents, &mut derived, ins, &addr.base)
                }
                InstructionKind::Take { addr } => link(&mut parents, &mut derived, ins, &addr.base),
                _ => {}
            }
        }
    }
    parents
}

/// Project a register state onto the capability mask sci's Referee uses at
/// phi joins. This mirrors `CapEntry::project_mask` / `FnState::mask_of`.
fn phi_state_mask(state: &RegState) -> u16 {
    use crate::mask::bit;
    match state {
        RegState::Undefined | RegState::Conflict => bit::UNINITIALIZED,
        RegState::Owned { kind: RegKind::Scalar } => bit::UNTRACKED,
        RegState::Owned { .. } => bit::ACTIVE,
        RegState::Moved | RegState::Released => bit::CONSUMED,
        RegState::Borrowed { .. } => bit::ACTIVE | bit::BORROW_VIEW,
    }
}

fn phi_warning<S: RegStateBackend>(
    function: &Function,
    conflicts: Vec<(String, RegState, RegState)>,
    sink: &mut DiagSink,
    opts: &VerifyOptions,
    loc: SourceLoc,
    left_state: &S,
    right_state: &S,
) {
    if !opts.check_phi {
        return;
    }
    // A2: sci reports a PhiStateConflict trap at the incoming branch when
    // snapshots disagree; a warning that never affects the exit code is not
    // parity. Callers pass the current block's terminator position (sci
    // reports the jmp/br line, not the target label).
    for (name, left, right) in conflicts {
        let left_mask = phi_state_mask(&left);
        let right_mask = phi_state_mask(&right);
        let left_flags = left_state.flag_get(&name);
        let right_flags = right_state.flag_get(&name);
        // Sci's join lattice only rejects mask pairs that are incompatible
        // under `snapshotStatesCompatible` / `mergeJoinMask`. An ephemeral
        // scalar temporary (sci regFlagEphemeralScalar; a slaz `^tag` move of
        // a value loaded from a state slot) carries no ownership, so a
        // consumed-vs-live join of such a temporary is compatible too —
        // otherwise sars reports E1015 on correct async-loop programs that
        // sci accepts.
        let ephemeral_temporary = (left_flags | right_flags) & reg_flag::EPHEMERAL != 0;
        let consumed_vs_live = matches!(
            (&left, &right),
            (RegState::Moved | RegState::Released, RegState::Owned { .. })
                | (RegState::Owned { .. }, RegState::Moved | RegState::Released)
        );
        let compatible = crate::merge::phi_join_masks_compatible(left_mask, right_mask)
            || (ephemeral_temporary
                && consumed_vs_live
                && ((left_mask == crate::mask::bit::CONSUMED
                    && (right_mask == crate::mask::bit::UNTRACKED
                        || right_mask == crate::mask::bit::ACTIVE))
                    || (right_mask == crate::mask::bit::CONSUMED
                        && (left_mask == crate::mask::bit::UNTRACKED
                            || left_mask == crate::mask::bit::ACTIVE))));
        if compatible {
            continue;
        }
        // Restrict the hard error to the exact shape sci rejects in the
        // source-level fail-before: one path consumed/released a live value
        // while another path reaches the join with that value still owned.
        // Other coarse-model conflicts (e.g. a rebound parameter becoming a
        // scalar on a loop back-edge, rosetta 314) stay warnings until a
        // clean fail-before pins down sci's PATCH join semantics.
        if !consumed_vs_live {
            let diagnostic = Diagnostic::new(
                Trap::PhiStateConflict,
                format!("phi merge conflict for register '{name}': {left:?} versus {right:?}"),
                loc.clone(),
            )
            .in_function(function.name())
            .for_register(name)
            .with_hint("make the register state agree on all incoming control-flow paths");
            sink.push_warning(diagnostic);
            continue;
        }
        let diagnostic = Diagnostic::new(
            Trap::PhiStateConflict,
            "incoming control-flow states do not agree",
            loc.clone(),
        )
        .in_function(function.name())
        .for_register(name)
        .with_hint("make the register state agree on all incoming control-flow paths");
        sink.push_error(diagnostic);
    }
}

fn check_function<S: RegStateBackend>(function: &Function, program: &Program, opts: &VerifyOptions, sink: &mut DiagSink) {
    let cfg = cfg::build(function, sink);
    if cfg.successors.is_empty() {
        return;
    }

    let mut in_states: Vec<Option<S>> = vec![None; cfg.successors.len()];
    in_states[0] = Some(initial_state::<S>(function));
    // B9 batch D: seed the function-level facts sci computes around its
    // linear scan — the syntactic consumed set (a) and the @const flag
    // seed (sci collect_metadata seeds const registers with the const
    // flag; sars keeps consts out of the register file, so seed the
    // side table the exit scan reads through borrow origins (e)) —
    // plus the per-function scan facts (b)/(c) handed to each RuleCtx.
    if let Some(state0) = in_states[0].as_mut() {
        seed_consumed_in_function(function, state0);
        for constant in &program.consts {
            state0.flag_set(&constant.name, reg_flag::CONST_DATA);
        }
    }
    let fatal_terminated = function_fatal_terminated(function);
    let interior_parents = compute_interior_parents(function);
    let mut worklist = VecDeque::new();
    worklist.push_back(0usize);
    let mut atomics: HashMap<String, u8> = HashMap::new();
    let mut steps = 0usize;

    while let Some(index) = worklist.pop_front() {
        steps += 1;
        if steps > 100_000 {
            break;
        }
        let mut state = match &in_states[index] {
            Some(existing) => existing.clone(),
            None => continue,
        };
        for instruction in &function.blocks[index].instrs {
            let mut context = rules::RuleCtx {
                program,
                opts,
                sink,
                func_name: function.name(),
                signature: &function.sig,
                atomics: &mut atomics,
                fatal_terminated,
                interior_parents: Some(&interior_parents),
            };
            rules::transfer(instruction, &mut state, &mut context);
        }
        let branch_loc = function.blocks[index]
            .instrs
            .last()
            .map(|ins| ins.loc.clone())
            .unwrap_or_else(|| function.blocks[index].loc.clone());
        for &successor in &cfg.successors[index] {
            let merged = match &in_states[successor] {
                None => state.clone(),
                Some(previous) => {
                    let (merged, conflicts) = previous.merge(&state);
                    phi_warning(
                        function,
                        conflicts,
                        sink,
                        opts,
                        branch_loc.clone(),
                        previous,
                        &state,
                    );
                    merged
                }
            };
            let changed = in_states[successor]
                .as_ref()
                .map(|previous| !previous.is_same(&merged))
                .unwrap_or(true);
            if changed {
                in_states[successor] = Some(merged);
                if !worklist.contains(&successor) {
                    worklist.push_back(successor);
                }
            }
        }
    }
}

/// E1: run the interior-pointer pre-passes exactly once per function.
fn run_static_bounds(function: &Function, program: &Program, opts: &VerifyOptions, sink: &mut DiagSink) {
    let mut context = rules::RuleCtx {
        program,
        opts,
        sink,
        func_name: function.name(),
        signature: &function.sig,
        atomics: &mut HashMap::new(),
        fatal_terminated: false,
        interior_parents: None,
    };
    bounds::check_static_bounds::<FnState>(function, &mut context);
    bounds::check_overlapping_borrows::<FnState>(function, &mut context);
    bounds::check_shared_borrow_writes::<FnState>(function, &mut context);
}

pub fn verify(program: &Program, opts: &VerifyOptions) -> Result<VerifyReport, Vec<Diagnostic>> {
    let mut sink = DiagSink::default();
    let gas = gas_total(program.functions.iter());
    if let Some(first) = program.functions.first() {
        check_gas(gas, first, opts, &mut sink);
    }
    let mut report = VerifyReport { gas_used: gas, ..VerifyReport::default() };
    for bind in &program.npm_binds {
        if !program.has_extern(&bind.extern_name) {
            sink.push_error(
                Diagnostic::new(
                    Trap::UnknownRegister,
                    format!("#npm_bind target '@{}' is not declared as @extern", bind.extern_name),
                    bind.loc.clone(),
                )
                .with_hint("declare the extern before binding it with #npm_bind"),
            );
        }
    }
    for function in &program.functions {
        if opts.use_regstate {
            check_function::<CapabilityState>(function, program, opts, &mut sink);
        } else {
            check_function::<FnState>(function, program, opts, &mut sink);
        }
        run_static_bounds(function, program, opts, &mut sink);
        report.functions_checked += 1;
        report.instructions_checked += function.all_instructions().len();
    }
    if !sink.errors.is_empty() {
        return Err(sink.errors);
    }
    report.warnings = sink.warnings;
    Ok(report)
}

pub fn verify_function(
    function: &Function,
    program: &Program,
    opts: &VerifyOptions,
) -> Result<VerifyReport, Vec<Diagnostic>> {
    let mut sink = DiagSink::default();
    let gas = gas_total(std::iter::once(function));
    check_gas(gas, function, opts, &mut sink);
    if opts.use_regstate {
        check_function::<CapabilityState>(function, program, opts, &mut sink);
    } else {
        check_function::<FnState>(function, program, opts, &mut sink);
    }
    run_static_bounds(function, program, opts, &mut sink);
    if !sink.errors.is_empty() {
        return Err(sink.errors);
    }
    Ok(VerifyReport {
        gas_used: gas,
        functions_checked: 1,
        instructions_checked: function.all_instructions().len(),
        warnings: sink.warnings,
    })
}
