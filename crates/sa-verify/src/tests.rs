use super::*;
use sa_ir::{
    Block, CapPrefix, Function, Instruction, InstructionKind, Operand, ParamSpec, PrimType,
    Signature, SourceLoc,
};

fn loc(line: u32) -> SourceLoc {
    SourceLoc::new("test.sa", line, 1)
}

fn ins(kind: InstructionKind, line: u32) -> Instruction {
    Instruction::new(kind, loc(line), "")
}

fn block(label: &str, instrs: Vec<Instruction>, line: u32) -> Block {
    let mut result = Block::new(label, loc(line));
    result.instrs = instrs;
    result
}

fn function(name: &str, blocks: Vec<Block>) -> Function {
    let mut result = Function::new(Signature::new(name), loc(1));
    result.blocks = blocks;
    result
}

fn program(functions: Vec<Function>) -> Program {
    let mut result = Program::new();
    result.functions = functions;
    result
}

fn has_trap(errors: &[Diagnostic], trap: Trap) -> bool {
    errors.iter().any(|diagnostic| diagnostic.trap == trap)
}

#[test]
fn valid_program_returns_ok() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
                ins(InstructionKind::Release { reg: "a".into() }, 3),
                ins(InstructionKind::Return { value: None }, 4),
            ],
            1,
        )],
    );
    let program = program(vec![source]);
    let report = verify(&program, &VerifyOptions::default()).expect("valid program");
    assert_eq!(report.functions_checked, 1);
    assert_eq!(report.instructions_checked, 3);
    assert!(report.warnings.is_empty());
}

#[test]
fn use_after_move_is_rejected() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
                ins(InstructionKind::Move { src: Operand::reg("a") }, 3).with_dest("b"),
                ins(
                    InstructionKind::Op {
                        op: sa_ir::OpKind::Add,
                        args: vec![Operand::reg("a"), Operand::Int(1)],
                    },
                    4,
                )
                .with_dest("c"),
                ins(InstructionKind::Return { value: None }, 5),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::UseAfterMove), "{errors:?}");
    assert!(errors[0].register.as_deref() == Some("a"));
    assert!(errors[0].function.as_deref() == Some("main"));
}

#[test]
fn double_mutable_borrow_is_rejected() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
                ins(InstructionKind::Borrow { src: Operand::reg("a"), mutable: true }, 3).with_dest("b"),
                ins(InstructionKind::Borrow { src: Operand::reg("a"), mutable: true }, 4).with_dest("c"),
                ins(InstructionKind::Return { value: None }, 5),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::DoubleMutableBorrow), "{errors:?}");
}

#[test]
fn shared_then_mutable_borrow_is_rejected() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
                ins(InstructionKind::Borrow { src: Operand::reg("a"), mutable: false }, 3).with_dest("b"),
                ins(InstructionKind::Borrow { src: Operand::reg("a"), mutable: true }, 4).with_dest("c"),
                ins(InstructionKind::Return { value: None }, 5),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::BorrowConflict), "{errors:?}");
}

#[test]
fn memory_leak_is_reported_with_hint() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::MemoryLeak), "{errors:?}");
    assert!(errors.iter().any(|diagnostic| diagnostic
        .hint
        .as_deref()
        .map(|hint| hint.contains("!a"))
        .unwrap_or(false)));
}

#[test]
fn returned_allocation_is_not_a_leak() {
    let mut signature = Signature::new("main");
    signature.return_ty = PrimType::Ptr;
    let mut source = Function::new(signature, loc(1));
    source.blocks.push(block(
        "L_entry",
        vec![
            ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
            ins(InstructionKind::Return { value: Some(Operand::reg("a")) }, 3),
        ],
        1,
    ));
    verify(&program(vec![source]), &VerifyOptions::default()).expect("no leak");
}

#[test]
fn unknown_register_is_rejected() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(
                    InstructionKind::Op {
                        op: sa_ir::OpKind::Add,
                        args: vec![Operand::reg("missing"), Operand::Int(1)],
                    },
                    2,
                )
                .with_dest("c"),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::UnknownRegister), "{errors:?}");
}

#[test]
fn duplicate_label_is_rejected() {
    let source = function(
        "main",
        vec![
            block("L_same", vec![ins(InstructionKind::Jmp { target: "L_same".into() }, 2)], 1),
            block("L_same", vec![ins(InstructionKind::Return { value: None }, 4)], 3),
        ],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::DuplicateLabel), "{errors:?}");
}

#[test]
fn jump_to_unknown_label_is_rejected() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Jmp { target: "L_missing".into() }, 2),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::UnknownRegister), "{errors:?}");
    assert!(errors.iter().any(|diagnostic| diagnostic.message.contains("label")));
}

#[test]
fn capability_mismatch_is_rejected() {
    let mut signature = Signature::new("helper");
    signature.params.push(ParamSpec::new("p", PrimType::I64, CapPrefix::ByValue));
    let mut helper = Function::new(signature, loc(1));
    helper.blocks.push(block(
        "L_entry",
        vec![ins(InstructionKind::Return { value: None }, 2)],
        1,
    ));
    let main = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
                ins(
                    InstructionKind::Call {
                        target: "helper".into(),
                        args: vec![sa_ir::CallArg::new(CapPrefix::Raw, Operand::reg("a"))],
                    },
                    3,
                ),
                ins(InstructionKind::Release { reg: "a".into() }, 4),
                ins(InstructionKind::Return { value: None }, 5),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![helper, main]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::CapabilityMismatch), "{errors:?}");
}

#[test]
fn missing_call_target_is_rejected() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Call { target: "ghost".into(), args: Vec::new() }, 2),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::UnknownRegister), "{errors:?}");
}

#[test]
fn gas_limit_is_enforced() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
                ins(InstructionKind::Release { reg: "a".into() }, 3),
                ins(InstructionKind::Return { value: None }, 4),
            ],
            1,
        )],
    );
    let options = VerifyOptions { max_gas: 2, ..VerifyOptions::default() };
    let errors = verify(&program(vec![source]), &options).unwrap_err();
    assert!(has_trap(&errors, Trap::GasExceeded), "{errors:?}");
}

#[test]
fn consumed_parameter_on_one_path_is_a_phi_error() {
    let mut source = function(
        "main",
        vec![
            block(
                "L_entry",
                vec![
                    ins(
                        InstructionKind::Br {
                            cond: Operand::reg("c"),
                            then_label: "L_left".into(),
                            else_label: "L_right".into(),
                        },
                        2,
                    ),
                ],
                1,
            ),
            block(
                "L_left",
                vec![
                    ins(InstructionKind::Alloc { size: Operand::Int(8) }, 4).with_dest("a"),
                    ins(InstructionKind::Jmp { target: "L_join".into() }, 5),
                ],
                3,
            ),
            block(
                "L_right",
                vec![
                    ins(InstructionKind::Move { src: Operand::reg("p") }, 7).with_dest("a"),
                    ins(InstructionKind::Jmp { target: "L_join".into() }, 8),
                ],
                6,
            ),
            block(
                "L_join",
                vec![ins(InstructionKind::Return { value: None }, 10)],
                9,
            ),
        ],
    );
    source.locals.push("c".into());
    source.sig.params.push(ParamSpec::new("p", PrimType::I64, CapPrefix::ByValue));
    let errors = verify(&program(vec![source]), &VerifyOptions::default())
        .expect_err("consumed-vs-live parameter join must be an error");
    assert!(has_trap(&errors, Trap::PhiStateConflict), "{errors:?}");
}

#[test]
fn consumed_on_one_path_is_a_phi_error() {
    let mut source = function(
        "main",
        vec![
            block(
                "L_entry",
                vec![ins(
                    InstructionKind::Br {
                        cond: Operand::reg("c"),
                        then_label: "L_left".into(),
                        else_label: "L_right".into(),
                    },
                    2,
                )],
                1,
            ),
            block(
                "L_left",
                vec![
                    ins(InstructionKind::Alloc { size: Operand::Int(8) }, 4).with_dest("a"),
                    ins(InstructionKind::Release { reg: "a".into() }, 5),
                    ins(InstructionKind::Jmp { target: "L_join".into() }, 6),
                ],
                3,
            ),
            block(
                "L_right",
                vec![
                    ins(InstructionKind::Alloc { size: Operand::Int(8) }, 8).with_dest("a"),
                    ins(InstructionKind::Jmp { target: "L_join".into() }, 9),
                ],
                7,
            ),
            block(
                "L_join",
                vec![ins(InstructionKind::Return { value: None }, 11)],
                10,
            ),
        ],
    );
    source.locals.push("c".into());
    let errors = verify(&program(vec![source]), &VerifyOptions::default())
        .expect_err("consumed-vs-live join must be an error");
    assert!(has_trap(&errors, Trap::PhiStateConflict), "{errors:?}");
}

#[test]
fn ephemeral_scalar_consumed_on_one_path_is_a_compatible_phi_join() {
    let mut source = function(
        "main",
        vec![
            block(
                "L_entry",
                vec![
                    ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("p"),
                    ins(
                        InstructionKind::Load {
                            addr: sa_ir::Address::new(Operand::reg("p"), 0),
                        },
                        3,
                    )
                    .with_dest("tag"),
                    ins(
                        InstructionKind::Br {
                            cond: Operand::reg("c"),
                            then_label: "L_left".into(),
                            else_label: "L_right".into(),
                        },
                        4,
                    ),
                ],
                1,
            ),
            block(
                "L_left",
                vec![
                    ins(InstructionKind::Move { src: Operand::reg("tag") }, 6),
                    ins(InstructionKind::Jmp { target: "L_join".into() }, 7),
                ],
                5,
            ),
            block(
                "L_right",
                vec![ins(InstructionKind::Jmp { target: "L_join".into() }, 9)],
                8,
            ),
            block(
                "L_join",
                vec![
                    ins(InstructionKind::Release { reg: "p".into() }, 11),
                    ins(InstructionKind::Return { value: None }, 12),
                ],
                10,
            ),
        ],
    );
    source.sig.params.push(ParamSpec::new("c", PrimType::I32, CapPrefix::ByValue));
    let report = verify(&program(vec![source]), &VerifyOptions::default())
        .expect("consumed-vs-live ephemeral scalar must merge like sci");
    assert!(!has_trap(&report.warnings, Trap::PhiStateConflict), "{:?}", report.warnings);
}

#[test]
fn fallthrough_is_a_warning() {
    let source = function(
        "main",
        vec![
            block("L_entry", vec![ins(InstructionKind::Nop, 2)], 1),
            block("L_next", vec![ins(InstructionKind::Return { value: None }, 4)], 3),
        ],
    );
    let report = verify(&program(vec![source]), &VerifyOptions::default()).expect("warning only");
    assert!(report.warnings.iter().any(|diagnostic| diagnostic.trap == Trap::FallthroughForbidden));
}

#[test]
fn fallible_contract_mismatch_is_rejected() {
    let mut signature = Signature::new("plain");
    signature.return_ty = PrimType::I32;
    let mut helper = Function::new(signature, loc(1));
    helper.blocks.push(block(
        "L_entry",
        vec![ins(InstructionKind::Return { value: Some(Operand::Int(1)) }, 2)],
        1,
    ));
    let main = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(
                    InstructionKind::Call { target: "plain".into(), args: Vec::new() },
                    2,
                )
                .with_dest("r"),
                ins(InstructionKind::Try { src: Operand::reg("r") }, 3).with_dest("v"),
                ins(InstructionKind::Return { value: None }, 4),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![helper, main]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::FallibleContractMismatch), "{errors:?}");
}

#[test]
fn extra_destinations_are_defined_by_their_instruction() {
    let mut exchange = ins(
        InstructionKind::Cmpxchg {
            addr: sa_ir::Address::new(Operand::reg("p"), 0),
            expected: Operand::Int(0),
            replacement: Operand::Int(1),
            order: sa_ir::AtomicOrdering::SeqCst,
        },
        3,
    )
    .with_dest("old");
    exchange.extra_dests = vec!["ok".into()];
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("p"),
                exchange,
                ins(InstructionKind::Release { reg: "old".into() }, 4),
                ins(InstructionKind::Release { reg: "ok".into() }, 5),
                ins(InstructionKind::Release { reg: "p".into() }, 6),
                ins(InstructionKind::Return { value: None }, 7),
            ],
            1,
        )],
    );
    verify(&program(vec![source]), &VerifyOptions::default()).expect("extra dests are defined");
}

#[test]
fn unused_allocation_is_still_a_leak() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("p"),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::MemoryLeak), "{errors:?}");
}

#[test]
fn allocation_stored_into_memory_is_not_a_leak() {
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::StackAlloc { size: Operand::Int(8) }, 2).with_dest("slot"),
                ins(
                    InstructionKind::Store {
                        addr: sa_ir::Address::new(Operand::reg("slot"), 0),
                        value: Operand::Int(1),
                    },
                    3,
                ),
                ins(InstructionKind::Return { value: None }, 4),
            ],
            1,
        )],
    );
    verify(&program(vec![source]), &VerifyOptions::default()).expect("stored allocation escaped");
}

#[test]
fn allocation_passed_to_call_is_not_a_leak() {
    let mut sink = function(
        "sink",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Release { reg: "p".into() }, 2),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    sink.sig.params.push(sa_ir::ParamSpec::new("p", PrimType::Ptr, CapPrefix::Borrow));
    let source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("p"),
                ins(
                    InstructionKind::Call {
                        target: "sink".into(),
                        args: vec![sa_ir::CallArg::new(CapPrefix::Borrow, Operand::reg("p"))],
                    },
                    3,
                ),
                ins(InstructionKind::Return { value: None }, 4),
            ],
            1,
        )],
    );
    verify(&program(vec![source, sink]), &VerifyOptions::default()).expect("passed allocation escaped");
}

#[test]
fn plain_assignment_of_param_keeps_source_usable() {
    let mut source = function(
        "main",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Assign { src: Operand::reg("p") }, 2).with_dest("q"),
                ins(
                    InstructionKind::Call {
                        target: "sink".into(),
                        args: vec![sa_ir::CallArg::new(CapPrefix::Raw, Operand::reg("p"))],
                    },
                    3,
                ),
                ins(InstructionKind::Release { reg: "q".into() }, 4),
                ins(InstructionKind::Return { value: None }, 5),
            ],
            1,
        )],
    );
    source.sig.params.push(sa_ir::ParamSpec::new("p", PrimType::Ptr, CapPrefix::Raw));
    let mut sink = function("sink", vec![block("L_entry", vec![ins(InstructionKind::Return { value: None }, 2)], 1)]);
    sink.sig.params.push(sa_ir::ParamSpec::new("p", PrimType::Ptr, CapPrefix::Raw));
    verify(&program(vec![source, sink]), &VerifyOptions::default())
        .expect("assigning a param is a copy");
}

#[test]
fn live_borrow_param_in_indirect_dispatch_is_a_leak() {
    let mut source = function(
        "dispatch",
        vec![block(
            "L_entry",
            vec![
                ins(
                    InstructionKind::CallIndirect {
                        target: Operand::Symbol("vt".into()),
                        args: vec![sa_ir::CallArg::new(CapPrefix::Borrow, Operand::reg("slot"))],
                    },
                    2,
                ),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    source
        .sig
        .params
        .push(ParamSpec::new("slot", PrimType::Ptr, CapPrefix::Borrow));
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::MemoryLeak), "{errors:?}");
}

#[test]
fn live_borrow_param_is_an_exit_leak() {
    // B9 batch B / sci semantics: a borrow param is a live view at exit
    // and must be released (`!slot`); sci reports E1012 for the
    // unreleased shape. The old test's exemption was sars's
    // indirect-dispatch approximation, removed with the mask+flags scan.
    let mut source = function(
        "reads",
        vec![block("L_entry", vec![ins(InstructionKind::Return { value: None }, 2)], 1)],
    );
    source
        .sig
        .params
        .push(ParamSpec::new("slot", PrimType::Ptr, CapPrefix::Borrow));
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::MemoryLeak), "{errors:?}");
    assert!(errors.iter().any(|diagnostic| diagnostic.register.as_deref() == Some("slot")));
}

#[test]
fn unreleased_owned_ptr_param_is_an_exit_leak() {
    let mut source = function(
        "consume",
        vec![block("L_entry", vec![ins(InstructionKind::Return { value: None }, 2)], 1)],
    );
    source
        .sig
        .params
        .push(ParamSpec::new("handle", PrimType::Ptr, CapPrefix::Move));
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::MemoryLeak), "{errors:?}");
    assert!(errors.iter().any(|diagnostic| diagnostic.register.as_deref() == Some("handle")));
}

#[test]
fn released_owned_ptr_param_is_not_an_exit_leak() {
    let mut source = function(
        "consume",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Release { reg: "handle".into() }, 2),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    source
        .sig
        .params
        .push(ParamSpec::new("handle", PrimType::Ptr, CapPrefix::ByValue));
    verify(&program(vec![source]), &VerifyOptions::default()).expect("released param is not a leak");
}

#[test]
fn moved_owned_ptr_param_is_not_an_exit_leak() {
    let mut source = function(
        "consume",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Move { src: Operand::reg("handle") }, 2).with_dest("moved"),
                ins(InstructionKind::Release { reg: "moved".into() }, 3),
                ins(InstructionKind::Return { value: None }, 4),
            ],
            1,
        )],
    );
    source
        .sig
        .params
        .push(ParamSpec::new("handle", PrimType::Ptr, CapPrefix::Move));
    verify(&program(vec![source]), &VerifyOptions::default()).expect("moved param is not a leak");
}

#[test]
fn live_scalar_param_is_an_exit_leak() {
    // B9 batch B / sci semantics: a scalar param is Active at exit
    // (sci mask 1) and must be released; the ephemeral exemption covers
    // in-body temps, not parameters. sci reports E1012 here.
    let mut source = function(
        "consume",
        vec![block("L_entry", vec![ins(InstructionKind::Return { value: None }, 2)], 1)],
    );
    source
        .sig
        .params
        .push(ParamSpec::new("n", PrimType::I32, CapPrefix::ByValue));
    let errors = verify(&program(vec![source]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::MemoryLeak), "{errors:?}");
    assert!(errors.iter().any(|diagnostic| diagnostic.register.as_deref() == Some("n")));
}

#[test]
fn verify_function_checks_only_one_function() {
    let main = function(
        "main",
        vec![block("L_entry", vec![ins(InstructionKind::Return { value: None }, 2)], 1)],
    );
    let other = function(
        "other",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("a"),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    let program = program(vec![main.clone(), other]);
    let report = verify_function(&main, &program, &VerifyOptions::default()).expect("main is valid");
    assert_eq!(report.functions_checked, 1);
    assert_eq!(report.instructions_checked, 1);
}

#[test]
fn borrow_arg_to_by_value_ptr_param_is_accepted() {
    let mut callee = function(
        "log_emit",
        vec![block(
            "L_entry",
            vec![
                ins(InstructionKind::Release { reg: "msg".into() }, 2),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    callee
        .sig
        .params
        .push(ParamSpec::new("msg", PrimType::Ptr, CapPrefix::ByValue));
    let mut caller = function(
        "consumer",
        vec![block(
            "L_entry",
            vec![
                ins(
                    InstructionKind::Call {
                        target: "log_emit".into(),
                        args: vec![sa_ir::CallArg::new(CapPrefix::Borrow, Operand::reg("MSG"))],
                    },
                    2,
                ),
                ins(InstructionKind::Release { reg: "MSG".into() }, 3),
                ins(InstructionKind::Return { value: None }, 4),
            ],
            1,
        )],
    );
    caller
        .sig
        .params
        .push(ParamSpec::new("MSG", PrimType::Ptr, CapPrefix::Borrow));
    verify(&program(vec![callee, caller]), &VerifyOptions::default())
        .expect("borrow arg to by-value ptr param mirrors sci callPrefixMatchesParam (257)");
}

#[test]
fn borrow_arg_to_by_value_scalar_param_is_rejected() {
    let mut callee = function(
        "link_target",
        vec![block("L_entry", vec![ins(InstructionKind::Return { value: None }, 2)], 1)],
    );
    callee
        .sig
        .params
        .push(ParamSpec::new("slot", PrimType::I32, CapPrefix::ByValue));
    let mut caller = function(
        "consumer",
        vec![block(
            "L_entry",
            vec![
                ins(
                    InstructionKind::Call {
                        target: "link_target".into(),
                        args: vec![sa_ir::CallArg::new(CapPrefix::Borrow, Operand::reg("slot"))],
                    },
                    2,
                ),
                ins(InstructionKind::Return { value: None }, 3),
            ],
            1,
        )],
    );
    caller
        .sig
        .params
        .push(ParamSpec::new("slot", PrimType::Ptr, CapPrefix::Borrow));
    let errors = verify(&program(vec![callee, caller]), &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::CapabilityMismatch), "{errors:?}");
}

// ---- B5/transfer（sci armTransfer parity，25027 zcode 2026-11-28）----

fn transfer_case(instrs: Vec<Instruction>) -> Program {
    program(vec![function("main", vec![block("L_entry", instrs, 1)])])
}

fn transfer(container: &str, value: &str, line: u32) -> Instruction {
    ins(
        InstructionKind::Transfer {
            container: Operand::Reg(container.into()),
            value: Operand::Reg(value.into()),
        },
        line,
    )
}

#[test]
fn transfer_moves_ownership_into_container() {
    // sci armTransfer happy path: value retires to Consumed, container
    // stays ACTIVE and gains owns_children; exit leak check is satisfied.
    let source = transfer_case(vec![
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("x"),
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 3).with_dest("y"),
        transfer("x", "y", 4),
        ins(InstructionKind::Release { reg: "x".into() }, 5),
        ins(InstructionKind::Return { value: None }, 6),
    ]);
    let report = verify(&source, &VerifyOptions::default()).expect("legal transfer");
    assert_eq!(report.instructions_checked, 5);
}

#[test]
fn transfer_into_borrowed_container_is_rejected() {
    // sci: destination is a borrow view -> transfer_into_borrow.
    let source = transfer_case(vec![
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("x"),
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 3).with_dest("y"),
        ins(InstructionKind::Borrow { src: Operand::Reg("x".into()), mutable: false }, 4).with_dest("b"),
        transfer("b", "y", 5),
        ins(InstructionKind::Release { reg: "b".into() }, 6),
        ins(InstructionKind::Return { value: None }, 7),
    ]);
    let errors = verify(&source, &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::TransferIntoBorrow), "{errors:?}");
}

#[test]
fn transfer_with_active_borrows_is_rejected() {
    // sci hasActiveBorrowRefs: the container is exclusively borrowed.
    let source = transfer_case(vec![
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("x"),
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 3).with_dest("y"),
        ins(InstructionKind::Borrow { src: Operand::Reg("x".into()), mutable: true }, 4).with_dest("b"),
        transfer("x", "y", 5),
        ins(InstructionKind::Release { reg: "b".into() }, 6),
        ins(InstructionKind::Return { value: None }, 7),
    ]);
    let errors = verify(&source, &VerifyOptions::default()).unwrap_err();
    // B5-fix (#19691): after `borrow_mut x` the container x is LOCKED_MUT
    // without ACTIVE (0x04). sci armTransfer checks ACTIVE before borrow
    // refs and reports use_after_move 1009 for this state (case9), so this
    // assertion follows the sci oracle rather than borrow_conflict.
    assert!(has_trap(&errors, Trap::UseAfterMove), "{errors:?}");
}

#[test]
fn transfer_into_consumed_container_is_rejected() {
    // sci: container no longer active -> use_after_move.
    let source = transfer_case(vec![
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("x"),
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 3).with_dest("y"),
        ins(InstructionKind::Move { src: Operand::Reg("x".into()) }, 4),
        transfer("x", "y", 5),
        ins(InstructionKind::Return { value: None }, 6),
    ]);
    let errors = verify(&source, &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::UseAfterMove), "{errors:?}");
}

#[test]
fn transfer_requires_register_operands() {
    // sci: non-register operand -> transfer_into_borrow
    // "transfer requires register operands".
    let source = transfer_case(vec![
        ins(InstructionKind::Alloc { size: Operand::Int(8) }, 2).with_dest("x"),
        ins(InstructionKind::Transfer {
            container: Operand::Int(8),
            value: Operand::Reg("x".into()),
        }, 3),
        ins(InstructionKind::Return { value: None }, 4),
    ]);
    let errors = verify(&source, &VerifyOptions::default()).unwrap_err();
    assert!(has_trap(&errors, Trap::TransferIntoBorrow), "{errors:?}");
}

#[test]
fn transfer_own_truth_table_covers_sci_trap_masks() {
    // 真值表逐掩码覆盖 sci 四种报文（批复 #19201 第②点要求）。
    use crate::mask::{lookup, Op, TrapKind};

    // transfer_into_borrow: borrow_view / ffi_borrow / interior_ptr /
    // active+borrow_view 组合。
    for mask in [0x10u16, 0x20, 0x200, 0x11] {
        let row = lookup(mask, Op::TransferOwn)
            .unwrap_or_else(|| panic!("mask {mask:#x} missing from TRUTH_TABLE"));
        assert!(!row.legal, "{mask:#x}");
        assert!(
            matches!(row.trap, Some(TrapKind::TransferIntoBorrow)),
            "{mask:#x} -> {row:?}"
        );
    }
    // transfer_into_immutable: 纯 immutable 位与 active|immutable 组合。
    for mask in [0x100u16, 0x101] {
        let row = lookup(mask, Op::TransferOwn)
            .unwrap_or_else(|| panic!("mask {mask:#x} missing from TRUTH_TABLE"));
        assert!(!row.legal, "{mask:#x}");
        assert!(
            matches!(row.trap, Some(TrapKind::TransferIntoImmutable)),
            "{mask:#x} -> {row:?}"
        );
    }
    // B5-fix (#19691): consumed (0x08) and locked-without-ACTIVE (0x02/0x04)
    // containers all report use_after_move, matching sci armTransfer's
    // ACTIVE check that precedes hasActiveBorrowRefs (case8b/case9).
    for (mask, expected) in [
        (0x08u16, TrapKind::UseAfterMove),
        (0x02, TrapKind::UseAfterMove),
        (0x04, TrapKind::UseAfterMove),
    ] {
        let row = lookup(mask, Op::TransferOwn)
            .unwrap_or_else(|| panic!("mask {mask:#x} missing from TRUTH_TABLE"));
        assert!(!row.legal, "{mask:#x}");
        assert!(
            matches!(row.trap, Some(ref t) if std::mem::discriminant(t) == std::mem::discriminant(&expected)),
            "{mask:#x} -> {row:?}"
        );
    }
    // 合法 dest 行：保持 ACTIVE 并加 owns_children（布尔位）。
    let row = lookup(0x01, Op::TransferOwn).expect("0x01 row");
    assert!(row.legal);
    assert_eq!(row.new_mask, 0x401);
    let row = lookup(0x401, Op::TransferOwn).expect("0x401 row");
    assert!(row.legal);
    assert_eq!(row.new_mask, 0x401);
}

#[test]
fn escaped_borrow_param_can_be_redefined_after_copy() {
    let mut f = function(
        "f",
        vec![block(
            "L_ENTRY",
            vec![
                ins(InstructionKind::Assign { src: Operand::reg("sl") }, 2).with_dest("t"),
                ins(InstructionKind::StackAlloc { size: Operand::Int(8) }, 3).with_dest("sl"),
                ins(InstructionKind::Return { value: Some(Operand::reg("t")) }, 4),
            ],
            1,
        )],
    );
    f.sig.params.push(ParamSpec::new("sl", PrimType::Ptr, CapPrefix::Borrow));
    verify(&program(vec![f]), &VerifyOptions::default()).expect("escaped borrow param redefinition is legal");
}

#[test]
fn loop_carried_stack_alloc_can_be_redefined() {
    let f = function(
        "f",
        vec![
            block("L_ENTRY", vec![ins(InstructionKind::Jmp { target: "L_LOOP".into() }, 2)], 1),
            block(
                "L_LOOP",
                vec![
                    ins(InstructionKind::Assign { src: Operand::Int(0) }, 3).with_dest("tmp"),
                    ins(InstructionKind::StackAlloc { size: Operand::Int(8) }, 4).with_dest("got"),
                    ins(
                        InstructionKind::Store {
                            addr: sa_ir::Address::new(Operand::reg("got"), 0),
                            value: Operand::reg("tmp"),
                        },
                        5,
                    ),
                    ins(InstructionKind::Release { reg: "tmp".into() }, 6),
                    ins(InstructionKind::Jmp { target: "L_LOOP".into() }, 7),
                ],
                3,
            ),
        ],
    );
    verify(&program(vec![f]), &VerifyOptions::default()).expect("loop-carried stack alloc redefinition is legal");
}

#[test]
fn store_value_caret_move_is_consumed_at_exit() {
    let mut f = function(
        "f",
        vec![block(
            "L_ENTRY",
            vec![
                ins(InstructionKind::StackAlloc { size: Operand::Int(8) }, 2).with_dest("home"),
                Instruction::new(
                    InstructionKind::Store {
                        addr: sa_ir::Address::new(Operand::reg("home"), 0),
                        value: Operand::reg("s"),
                    },
                    loc(3),
                    "store home+0, s as ptr",
                ),
                ins(InstructionKind::Alloc { size: Operand::Int(32) }, 4).with_dest("out"),
                Instruction::new(
                    InstructionKind::Store {
                        addr: sa_ir::Address::new(Operand::reg("out"), 0),
                        value: Operand::reg("s"),
                    },
                    loc(5),
                    "store out+0, ^s as ptr",
                ),
                ins(InstructionKind::Return { value: Some(Operand::reg("out")) }, 6),
            ],
            1,
        )],
    );
    f.sig.params.push(ParamSpec::new("s", PrimType::Ptr, CapPrefix::Move));
    verify(&program(vec![f]), &VerifyOptions::default()).expect("^s in store value position consumes s");
}
