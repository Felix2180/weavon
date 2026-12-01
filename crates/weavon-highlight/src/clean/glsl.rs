//! Clean-room GLSL syntax.

use super::{Lang, M, Switch::*, common::*, opts};
use crate::syntax::Syntax;
use crate::token::TokenType::*;

#[cold]
pub(crate) fn syntax() -> Syntax {
    let lang = Lang::new(super::GLSL)
        .list("keywords", KEYWORDS)
        .list("types", TYPES)
        .list("builtins", BUILTINS)
        .list("functions", FUNCTIONS)
        .context("Normal", Normal, |c| {
            let c = slash_comments(c).rule_with(
                M::Char('#'),
                Preprocessor,
                Push("Directive"),
                opts().first_non_space(),
            );
            word_list_rules(
                c,
                &[
                    ("keywords", Keyword),
                    ("types", DataType),
                    ("builtins", BuiltIn),
                    ("functions", Function),
                ],
            )
            .rule(M::Re(r"[0-9]+\.\.[0-9]+"), Float, Stay)
            .rule(
                M::Re(r"(?:[0-9]+\.[0-9]*|\.[0-9]+)(?:[eE][-+]?[0-9]+)?"),
                Float,
                Stay,
            )
            .rule(M::Re(r"0[xX][0-9A-Fa-f]+|0[0-7]+\b"), BaseN, Stay)
            .rule(M::Re(r"[0-9]+"), DecVal, Stay)
            .rule(M::Re(r"[A-Za-z_]\w*(?=\s*\()"), Function, Stay)
            .rule(M::Ident, Normal, Stay)
            .rule(M::Char('.'), Operator, Push("Member"))
            .rule(M::AnyOf(super::c::OPERATORS), Operator, Stay)
        })
        .context("Member", Normal, |c| {
            c.rule(M::Ident, Function, Pop(1))
                .fallthrough(Pop(1))
                .line_end(Pop(1))
        })
        .context("Directive", Preprocessor, |c| c.line_end(Pop(1)));
    slash_comment_contexts(lang).build()
}

const BUILTINS: &[&str] = &[
    "abs",
    "all",
    "any",
    "atan",
    "clamp",
    "cos",
    "cross",
    "dFdx",
    "distance",
    "dot",
    "exp",
    "faceforward",
    "fract",
    "fwidth",
    "gl_FragCoord",
    "gl_FragDepth",
    "gl_FrontFacing",
    "gl_GlobalInvocationID",
    "gl_InstanceID",
    "gl_PointSize",
    "gl_Position",
    "gl_SampleID",
    "gl_VertexID",
    "inversesqrt",
    "length",
    "max",
    "min",
    "mix",
    "normalize",
    "pow",
    "reflect",
    "refract",
    "sign",
    "sin",
    "smoothstep",
    "sqrt",
    "step",
    "texelFetch",
    "texture",
    "textureGrad",
    "textureLod",
    "transpose",
];
const TYPES: &[&str] = &[
    "attribute",
    "binding",
    "bool",
    "bvec2",
    "bvec3",
    "bvec4",
    "centroid",
    "coherent",
    "component",
    "const",
    "double",
    "dvec2",
    "flat",
    "float",
    "highp",
    "in",
    "index",
    "inout",
    "int",
    "isampler2D",
    "ivec2",
    "ivec3",
    "ivec4",
    "location",
    "lowp",
    "mat2",
    "mat2x3",
    "mat3",
    "mat4",
    "mat4x2",
    "mediump",
    "noperspective",
    "out",
    "patch",
    "precision",
    "readonly",
    "restrict",
    "row_major",
    "sampler2D",
    "sampler2DArray",
    "sampler2DShadow",
    "sampler3D",
    "samplerCube",
    "shared",
    "smooth",
    "std140",
    "std430",
    "uint",
    "usampler2D",
    "uvec2",
    "varying",
    "vec2",
    "vec3",
    "vec4",
    "void",
    "volatile",
    "writeonly",
];
const FUNCTIONS: &[&str] = &["main"];
const KEYWORDS: &[&str] = &[
    "break",
    "buffer",
    "continue",
    "discard",
    "do",
    "else",
    "false",
    "for",
    "if",
    "invariant",
    "layout",
    "return",
    "struct",
    "subroutine",
    "true",
    "uniform",
    "while",
];
