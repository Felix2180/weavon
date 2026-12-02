//! Clean-room FASM, GNU Assembler and NASM syntaxes.

use super::{Ctx, Lang, M, Switch::*, common, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn nasm() -> Syntax {
    let lang = Lang::new(super::NASM)
        .weak_delims(".%")
        .list("instructions", INSTRUCTIONS)
        .list("keywords", NASM_KEYWORDS)
        .list("control", NASM_CONTROL)
        .list("types", NASM_TYPES)
        .list("directives", NASM_DIRECTIVES)
        .list("registers", REGISTERS)
        .list("extended registers", EXTENDED_REGISTERS)
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, ";", "Comment");
            let c = labels(c)
                .rule(M::KwI("directives"), Other, Stay)
                .rule_with(M::Char('%'), Other, Stay, opts().first_non_space())
                .rule_with(
                    M::Re(r"\.[A-Za-z_]\w*"),
                    Normal,
                    Stay,
                    opts().first_non_space(),
                )
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::KwI("types"), DataType, Stay)
                .rule(M::KwI("instructions"), Keyword, Stay)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .rule(M::KwI("registers"), Keyword, Stay)
                .rule(M::KwI("extended registers"), Keyword, Stay)
                .rule(M::Re(VECTOR_REGISTER), Keyword, Stay)
                .rule(M::Re(r"\.[A-Za-z_]\w*"), Function, Stay)
                .rule(M::AnyOf("+-*/%&|^~[](),:$=<>"), Operator, Stay);
            intel_values(c)
        });
    intel_strings(lang).build()
}

#[cold]
pub(crate) fn fasm() -> Syntax {
    let lang = Lang::new(super::FASM)
        .list("instructions", INSTRUCTIONS)
        .list("builtins", FASM_BUILTINS)
        .list("control", FASM_CONTROL)
        .list("types", FASM_TYPES)
        .list("preprocessor", FASM_PREPROCESSOR)
        .list("registers", REGISTERS)
        .list("operators", &["defined", "used"])
        .context("Normal", Normal, |c| {
            let c = common::line_comment(c, ";", "Comment");
            let c = labels(c)
                .rule(M::Char('{'), Operator, Push("Structure Body"))
                .rule_with(
                    M::Word("equ"),
                    Preprocessor,
                    Stay,
                    opts().first_non_space().insensitive(),
                )
                .rule(M::KwI("preprocessor"), Preprocessor, Stay)
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::KwI("types"), DataType, Stay)
                .rule(M::KwI("instructions"), BuiltIn, Stay)
                .rule(M::KwI("builtins"), BuiltIn, Stay)
                .rule(M::KwI("registers"), Keyword, Stay)
                .rule(M::Re(VECTOR_REGISTER), Keyword, Stay)
                .rule(M::Re(r"(?i:r(?:[89]|1[0-5]))\b"), Keyword, Stay)
                .rule(M::KwI("operators"), Operator, Stay)
                .rule_with(
                    M::Re(r"\.[A-Za-z_]\w*"),
                    Normal,
                    Stay,
                    opts().first_non_space(),
                );
            intel_values(c).rule(M::AnyOf(".+-*/%&|^~[]()},:$=<>"), Operator, Stay)
        })
        .context("Structure Body", Normal, |c| {
            c.rule(M::Spaces, Normal, Stay)
                .rule(M::Re(r"\.[A-Za-z_]\w*"), Normal, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        });
    intel_strings(lang).build()
}

#[cold]
pub(crate) fn gnu_assembler() -> Syntax {
    let lang = Lang::new(super::GNUASSEMBLER)
        .weak_delims(".")
        .list("keywords", GNU_KEYWORDS)
        .list("control", GNU_CONTROL)
        .list("registers", REGISTERS)
        .list("extended registers", EXTENDED_REGISTERS)
        .context("Normal", Normal, |c| {
            let c = common::hash_comment(c)
                .rule(M::Char('@'), Comment, Push("Hash Comment"))
                .rule(M::Str("/*"), Comment, Push("Block Comment"));
            labels(c)
                .rule(M::KwI("keywords"), Keyword, Stay)
                .rule(M::KwI("control"), ControlFlow, Stay)
                .rule(M::Char('%'), Operator, Push("Register"))
                .rule(M::Char('"'), String, Push("Double Quote"))
                .rule(M::Re(r"'(?:\\.|[^'])'"), Char, Stay)
                .rule(M::Re(r"0[bB][01]+|0[xX][0-9A-Fa-f]+|0[0-7]+"), BaseN, Stay)
                .rule(M::Re(r"\$?[0-9]+"), DecVal, Stay)
                .rule(M::AnyOf("+-*/&|^~[](),:=<>"), Operator, Stay)
                .rule(M::Ident, Normal, Stay)
        })
        .context("Register", Normal, |c| {
            c.rule(M::KwI("registers"), Keyword, Pop(1))
                .rule(M::KwI("extended registers"), Keyword, Pop(1))
                .rule(M::Re(VECTOR_REGISTER), Keyword, Pop(1))
                .fallthrough(Pop(1))
        })
        .context("Block Comment", Comment, |c| {
            c.rule(M::Str("*/"), Comment, Pop(1)).include("##Comments")
        });
    let lang = common::hash_comment_context(lang);
    common::quoted(
        lang,
        "Double Quote",
        '"',
        String,
        Some((r"\\.", SpecialChar)),
    )
    .build()
}

#[cold]
fn labels(c: Ctx) -> Ctx {
    c.rule(M::Re(r"(?:\.?[A-Za-z_]\w*|[0-9]+):"), Function, Stay)
}

#[cold]
fn intel_values(c: Ctx) -> Ctx {
    c.rule(M::Re(r"0[xX][0-9A-Fa-f]+|0[bB][01]+"), BaseN, Stay)
        .rule(
            M::Re(r"[0-9][0-9A-Fa-f]*[hH]\b|[01]+[bB]\b|[0-7]+[oOqQ]\b"),
            BaseN,
            Stay,
        )
        .rule(M::Float, Float, Stay)
        .rule(M::Re(r"[0-9]+"), DecVal, Stay)
        .rule(M::Char('"'), String, Push("Double Quote"))
        .rule(M::Char('\''), String, Push("Single Quote"))
        .rule(M::Ident, Normal, Stay)
}

#[cold]
fn intel_strings(lang: Lang) -> Lang {
    let lang = common::line_comment_context(lang, "Comment");
    let lang = common::quoted(lang, "Double Quote", '"', String, None);
    common::quoted(lang, "Single Quote", '\'', String, None)
}

const INSTRUCTIONS: &[&str] = &[
    "adc", "add", "and", "bswap", "bt", "btc", "btr", "bts", "cdq", "clc", "cld", "cli", "cmc",
    "cmp", "cmpsb", "cmpsd", "cmpsq", "cmpsw", "cpuid", "cwd", "cwde", "daa", "das", "dec", "div",
    "enter", "hlt", "idiv", "imul", "in", "inc", "int", "into", "invd", "lea", "leave", "lodsb",
    "lodsd", "lodsq", "lodsw", "mov", "movaps", "movd", "movdqa", "movdqu", "movsb", "movsd",
    "movsq", "movss", "movsw", "movsx", "movsxd", "movzx", "mul", "neg", "nop", "not", "or", "out",
    "pop", "popa", "popad", "popf", "push", "pusha", "pushad", "pushf", "rcl", "rcr", "rdtsc",
    "rol", "ror", "sahf", "sal", "sar", "sbb", "scasb", "scasd", "scasq", "scasw", "shl", "shld",
    "shr", "shrd", "stc", "std", "sti", "stosb", "stosd", "stosq", "stosw", "sub", "test",
    "vaddps", "vmovdqa", "xadd", "xchg", "xor",
];

const NASM_KEYWORDS: &[&str] = &[
    "abs", "align", "bits", "common", "extern", "global", "loop", "rel", "section", "segment",
    "syscall",
];

const NASM_CONTROL: &[&str] = &[
    "call", "iret", "iretd", "iretq", "ja", "jae", "jb", "jbe", "jc", "je", "jg", "jge", "jl",
    "jle", "jmp", "jna", "jnae", "jnb", "jnbe", "jnc", "jne", "jng", "jnge", "jnl", "jnle", "jno",
    "jnp", "jns", "jnz", "jo", "jp", "jpe", "jpo", "js", "jz", "ret", "retf", "retn",
];

const NASM_TYPES: &[&str] = &[
    "byte", "db", "dd", "do", "dq", "dt", "dw", "dword", "dy", "dz", "equ", "oword", "ptr",
    "qword", "resb", "resd", "reso", "resq", "rest", "resw", "resy", "resz", "times", "tword",
    "word", "yword", "zword",
];

const NASM_DIRECTIVES: &[&str] = &[
    "%assign",
    "%define",
    "%elif",
    "%else",
    "%endif",
    "%endmacro",
    "%endrep",
    "%error",
    "%if",
    "%ifdef",
    "%ifndef",
    "%imacro",
    "%include",
    "%macro",
    "%rep",
    "%undef",
    "%unmacro",
    "%warning",
];

const FASM_BUILTINS: &[&str] = &[
    "align", "entry", "extrn", "format", "include", "load", "org", "public", "section", "segment",
    "store", "use16", "use32", "use64",
];

const FASM_CONTROL: &[&str] = &[
    "call", "iret", "iretd", "iretq", "ja", "jae", "jb", "jbe", "jc", "je", "jg", "jge", "jl",
    "jle", "jmp", "jna", "jnae", "jnb", "jnbe", "jnc", "jne", "jng", "jnge", "jnl", "jnle", "jno",
    "jnp", "jns", "jnz", "jo", "jp", "jpe", "jpo", "js", "jz", "ret", "retf", "retn", "syscall",
];

const FASM_TYPES: &[&str] = &[
    "byte", "db", "dd", "dq", "dt", "dw", "dword", "file", "ptr", "qword", "rb", "rd", "rq", "rt",
    "rw", "tword", "word",
];

const FASM_PREPROCESSOR: &[&str] = &[
    "common", "display", "else", "end", "err", "fix", "if", "irp", "irps", "label", "local",
    "macro", "match", "purge", "repeat", "rept", "restore", "restruc", "reverse", "struc",
    "virtual", "while",
];

const GNU_KEYWORDS: &[&str] = &[
    ".align",
    ".ascii",
    ".asciz",
    ".att_syntax",
    ".balign",
    ".byte",
    ".data",
    ".else",
    ".end",
    ".endif",
    ".endm",
    ".equ",
    ".file",
    ".fill",
    ".global",
    ".globl",
    ".hidden",
    ".if",
    ".include",
    ".intel_syntax",
    ".long",
    ".macro",
    ".org",
    ".p2align",
    ".quad",
    ".section",
    ".set",
    ".size",
    ".space",
    ".string",
    ".text",
    ".type",
    ".weak",
    ".word",
    ".zero",
    "addl",
    "addq",
    "andl",
    "andq",
    "cmpb",
    "cmpl",
    "cmpq",
    "decl",
    "decq",
    "incl",
    "incq",
    "leal",
    "leaq",
    "movb",
    "movl",
    "movq",
    "movw",
    "orl",
    "orq",
    "popq",
    "pushq",
    "subl",
    "subq",
    "syscall",
    "test",
    "testb",
    "testl",
    "testq",
    "xorl",
    "xorq",
];

const GNU_CONTROL: &[&str] = &[
    "call", "ja", "jae", "jb", "jbe", "jc", "je", "jg", "jge", "jl", "jle", "jmp", "jne", "jnz",
    "jz", "ret",
];

const EXTENDED_REGISTERS: &[&str] = &[
    "bpl", "dil", "eflags", "eip", "r10", "r10b", "r10d", "r10w", "r11", "r11b", "r11d", "r11w",
    "r12", "r12b", "r12d", "r12w", "r13", "r13b", "r13d", "r13w", "r14", "r14b", "r14d", "r14w",
    "r15", "r15b", "r15d", "r15w", "r8", "r8b", "r8d", "r8w", "r9", "r9b", "r9d", "r9w", "rip",
];

const VECTOR_REGISTER: &str = r"(?i:[xyz]mm(?:[0-9]|[12][0-9]|3[01]))\b";

const REGISTERS: &[&str] = &[
    "ah", "al", "ax", "bh", "bl", "bp", "bx", "ch", "cl", "cs", "cx", "dh", "di", "dl", "ds", "dx",
    "eax", "ebp", "ebx", "ecx", "edi", "edx", "es", "esi", "esp", "fs", "gs", "rax", "rbp", "rbx",
    "rcx", "rdi", "rdx", "rsi", "rsp", "si", "sp", "ss",
];
