#!/usr/bin/env python3
"""Differential oracle audits for open docs/ISSUES.md rows and common LaTeX packages."""

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import latex_diff  # noqa: E402


def issue_cases():
    return [
        # I-LTXR-01 / bibliography, subfigure, wrapfigure, longtable, p{}, multirow, input/include
        {"id": "I-LTXR-01:bibliography", "input": "\\bibliography{refs,more}\n"},
        {"id": "I-LTXR-01:addbibresource", "input": "\\addbibresource{refs.bib}\n"},
        {"id": "I-LTXR-01:thebibliography", "input": "\\begin{thebibliography}{9}\n\\bibitem{k1} Author. Title.\n\\bibitem[A1]{k2} Second.\n\\end{thebibliography}\n"},
        {"id": "I-LTXR-01:subfigure", "input": "\\begin{figure}\n\\begin{subfigure}{0.45\\textwidth}\n\\includegraphics{a.png}\n\\caption{Sub A}\\label{fig:a}\n\\end{subfigure}\n\\caption{Main}\\label{fig:main}\n\\end{figure}\n"},
        {"id": "I-LTXR-01:wrapfigure", "input": "\\begin{wrapfigure}{r}{0.5\\textwidth}\n\\includegraphics{a.png}\n\\caption{Wrapped}\n\\end{wrapfigure}\n"},
        {"id": "I-LTXR-01:p-col", "input": "\\begin{tabular}{p{0.3\\linewidth}p{0.7\\linewidth}}\nA & B \\\\\n\\end{tabular}\n"},
        {"id": "I-LTXR-01:p-col-textwidth", "input": "\\begin{tabular}{p{0.3\\textwidth}p{0.5\\columnwidth}}\nA & B \\\\\n\\end{tabular}\n"},
        {"id": "I-LTXR-01:include-files", "input": "Before\n\\include{part1}\nAfter\n", "files": {"part1.tex": "Inside part one.\n"}},
        # I-LTXR-09: \cites unclosed option
        {"id": "I-LTXR-09:cites-unclosed-opt", "input": "\\cites[ x\n"},
        {"id": "I-LTXR-09:cites-no-keys", "input": "\\cites x\n"},
        {"id": "I-LTXR-09:parencites-unclosed-opt", "input": "\\parencites[ x\n"},
        {"id": "I-LTXR-09:cites-after-key-unclosed", "input": "\\cites{a}[ x\n"},
        # I-LTXR-10: repeated unclosed ``
        {"id": "I-LTXR-10:unclosed-quotes-200", "input": "`` " * 200 + "\n"},
        # I-LTXR-16: nested brackets in description label
        {"id": "I-LTXR-16:desc-nested-bracket-cite", "input": "\\begin{description}\n\\item[\\parencite[5]{k}] d\n\\end{description}\n"},
        {"id": "I-LTXR-16:desc-nested-bracket-plain", "input": "\\begin{description}\n\\item[a[b]c] d\n\\end{description}\n"},
        # I-LTXR-17: macro missing required args in math
        {"id": "I-LTXR-17:math-macro-missing-dollar", "input": "\\newcommand{\\x}[2]{#1}$\\x{a}$ b\n"},
        {"id": "I-LTXR-17:math-macro-missing-paren", "input": "\\newcommand{\\x}[2]{#1}\\(\\x{a}\\) b\n"},
        {"id": "I-LTXR-17:math-macro-missing-bracket", "input": "\\newcommand{\\x}[2]{#1}\\[\\x{a}\\] b\n"},
        # I-LTXR-18: macro giving command without its argument
        {"id": "I-LTXR-18:macro-partial-cmd", "input": "\\newcommand{\\x}{\\textbf}\\x\\x{m}{n}\n"},
        {"id": "I-LTXR-18:macro-partial-cmd-eof", "input": "\\newcommand{\\x}{\\textbf}\\x\n"},
        {"id": "I-LTXR-18:macro-partial-emph", "input": "\\newcommand{\\x}{\\emph}\\x\\x{m}{n}\n"},
        # I-LTXR-19: DeclareMathOperator in text vs math
        {"id": "I-LTXR-19:math-op-text", "input": "\\DeclareMathOperator{\\x}{op}\\x[o]{a} c\n"},
        {"id": "I-LTXR-19:math-op-star-text", "input": "\\DeclareMathOperator*{\\x}{op}\\x[o]{a} c\n"},
        {"id": "I-LTXR-19:math-op-math", "input": "\\DeclareMathOperator{\\x}{op}$\\x(a)$\n"},
        {"id": "I-LTXR-19:math-op-star-math", "input": "\\DeclareMathOperator*{\\x}{op}$\\x_i$\n"},
        # I-LTXR-20: unclosed user-defined environment
        {"id": "I-LTXR-20:unclosed-user-env", "input": "\\newenvironment{e}{a}{b}\\begin{e}x\n"},
        {"id": "I-LTXR-20:unclosed-xparse-env", "input": "\\NewDocumentEnvironment{e}{}{a}{b}\\begin{e}x\n"},
        # I-LTXR-21: parse error position inside macro expansion
        {"id": "I-LTXR-21:macro-error-pos-section", "input": "\\newcommand{\\x}{\\section|}\n\\x\n"},
        {"id": "I-LTXR-21:macro-error-pos-label", "input": "\\def\\x{\\label|}\n\\x\n"},
        # I-LTXR-23: --verbose INFO messages
        {"id": "I-LTXR-23:info-skipped-macro-missing-arg", "input": "\\newcommand{\\x}[1]{#1}\\x\n", "verbose": True},
        {"id": "I-LTXR-23:info-skipped-maketitle", "input": "\\maketitle\n", "verbose": True},
        {"id": "I-LTXR-23:info-unescaped-amp", "input": "a & b\n", "verbose": True},
        {"id": "I-LTXR-23:info-usepackage", "input": "\\usepackage{amsmath}\n", "verbose": True},
        {"id": "I-LTXR-23:info-unknown-cmd", "input": "a \\foo{b} c\n", "verbose": True},
        # I-LTXR-24: \input in a paragraph
        {"id": "I-LTXR-24:input-in-para", "input": "a \\input{inc} b\n", "files": {"inc.tex": "Included \\emph{text}.\n"}},
        {"id": "I-LTXR-24:input-in-para-blank", "input": "a \\input{inc} b\n", "files": {"inc.tex": "First.\n\nSecond.\n"}},
        # I-LTXR-26: \number
        {"id": "I-LTXR-26:number-5", "input": "a \\number 5 b\n"},
        {"id": "I-LTXR-26:number-neg", "input": "a \\number-12 b\n"},
        {"id": "I-LTXR-26:number-raw", "input": "a \\number 5 b\n", "from": "latex+raw_tex"},
        # I-LTXR-33: undefined control symbols \; \: \! before group
        {"id": "I-LTXR-33:semi-group", "input": "\\;{a}\n"},
        {"id": "I-LTXR-33:colon-group", "input": "\\:{a}\n"},
        {"id": "I-LTXR-33:bang-group", "input": "\\!{a}\n"},
        {"id": "I-LTXR-33:semi-raw", "input": "a\\;{b}c\n", "from": "latex+raw_tex"},
        # I-LTXR-35: option spacing / multiple options / comments before option
        {"id": "I-LTXR-35:img-two-opts", "input": "\\includegraphics[a][b]{x}\n"},
        {"id": "I-LTXR-35:img-newline-opt", "input": "\\includegraphics\n[width=1cm]{x}\n"},
        {"id": "I-LTXR-35:footnote-blank-opt", "input": "\\footnote\n\n[0]{x}\n"},
        {"id": "I-LTXR-35:section-blank-opt", "input": "\\section\n\n[s]{x}\n"},
        {"id": "I-LTXR-35:footnote-comment-opt", "input": "\\footnote%c\n[0]{x}\n"},
        {"id": "I-LTXR-35:cite-blank-opt", "input": "\\cite[p]\n\n[q]{k}\n"},
        {"id": "I-LTXR-35:lstlisting-lang", "input": "\\begin{lstlisting}[language=Python]\nx=1\n\\end{lstlisting}\n"},
        # I-LTXR-36: accent on group with formatting commands
        {"id": "I-LTXR-36:accent-emph", "input": "\\'{\\emph{e}}\n"},
        {"id": "I-LTXR-36:accent-textbf-tail", "input": "\\'{\\textbf{e}x}\n"},
        {"id": "I-LTXR-36:accent-texttt", "input": "\\'{\\texttt{e}}\n"},
        {"id": "I-LTXR-36:accent-nested-group", "input": "\\'{{e}}\n"},
        {"id": "I-LTXR-36:accent-two-inlines", "input": "\\`{\\emph{a} b}\n"},
        {"id": "I-LTXR-36:accent-space-inside", "input": "\\'{ e}\n"},
        # I-LTXR-39: delimited \def with space or control word in parameter text
        {"id": "I-LTXR-39:def-space-delim", "input": "\\def\\x#1 #2.{<#1|#2>}\\x a b.\n"},
        {"id": "I-LTXR-39:def-ctrl-delim", "input": "\\def\\x#1\\foo#2.{<#1|#2>}\\x a\\foo b.\n"},
        # I-LTXR-41: +0.5\linewidth
        {"id": "I-LTXR-41:plus-dim", "input": "\\includegraphics[width=+0.5\\linewidth]{x}\n"},
        {"id": "I-LTXR-41:minus-dim", "input": "\\includegraphics[width=-0.5\\linewidth]{x}\n"},
        # I-LTXR-42: conditional matching around verbatim with %
        {"id": "I-LTXR-42:cond-verbatim-pct-fi", "input": "\\iffalse\n\\begin{verbatim}\n%\\fi\n\\end{verbatim}\n\\fi\nok\n"},
        {"id": "I-LTXR-42:cond-verb-pct-fi", "input": "\\iffalse\\verb|%\\fi|\\fi ok\n"},
        {"id": "I-LTXR-42:cond-comment-fi", "input": "\\iffalse %\\fi\nhidden\\fi ok\n"},
        {"id": "I-LTXR-42:cond-iftrue-verbatim-else", "input": "\\iftrue\n\\begin{verbatim}\n%\\else\n\\end{verbatim}\n\\else\nbad\n\\fi\n"},
        # I-LTXR-44: inline command without argument at EOF
        {"id": "I-LTXR-44:emph-eof", "input": "a \\emph"},
        {"id": "I-LTXR-44:textup-eof", "input": "a \\textup"},
        {"id": "I-LTXR-44:textmd-eof", "input": "a \\textmd"},
        {"id": "I-LTXR-44:textnormal-eof", "input": "a \\textnormal"},
        {"id": "I-LTXR-44:mbox-eof", "input": "a \\mbox"},
        {"id": "I-LTXR-44:textsf-eof", "input": "a \\textsf"},
        {"id": "I-LTXR-44:textrm-eof", "input": "a \\textrm"},
        {"id": "I-LTXR-44:textcolor-eof", "input": "a \\textcolor{red}"},
        # I-LTXR-49: citation key with control sequence
        {"id": "I-LTXR-49:cite-ctrl-key", "input": "\\cite{\\foo}\n"},
        {"id": "I-LTXR-49:cite-ctrl-key-second", "input": "\\cite{a,\\foo}\n"},
        {"id": "I-LTXR-49:citep-ctrl-key", "input": "\\citep{\\bar}\n"},
        # I-LTXR-52: options after footnotemark, lstlisting, stray item, proof
        {"id": "I-LTXR-52:footnotemark-two-opts", "input": "\\footnotemark[a][b]\n"},
        {"id": "I-LTXR-52:lstlisting-two-opts", "input": "\\begin{lstlisting}[a][b]\nx\n\\end{lstlisting}\n"},
        {"id": "I-LTXR-52:stray-item-two-opts", "input": "\\item[a][b] x\n"},
        {"id": "I-LTXR-52:proof-opt", "input": "\\begin{proof}[a]x\\end{proof}\n"},
        # I-LTXR-54: optcomment open cases
        {"id": "I-LTXR-54:caption-blank-opt", "input": "\\begin{figure}\\includegraphics{a.png}\\caption\n\n[s]{c}\\end{figure}\n"},
        {"id": "I-LTXR-54:caption-blank-arg", "input": "\\begin{figure}\\includegraphics{a.png}\\caption[s]\n\n{c}\\end{figure}\n"},
        {"id": "I-LTXR-54:caption-in-tabular", "input": "\\begin{tabular}{l}\\caption[s]{c}\\\\\\end{tabular}\n"},
        {"id": "I-LTXR-54:minipage-blank-opt", "input": "\\begin{minipage}\n\n[t]{3cm}x\\end{minipage}\n"},
        {"id": "I-LTXR-54:minipage-blank-arg", "input": "\\begin{minipage}[t]\n\n{3cm}x\\end{minipage}\n"},
        {"id": "I-LTXR-54:minipage-two-comments", "input": "\\begin{minipage}%c\n%d\n[t]{3cm}x\\end{minipage}\n"},
        {"id": "I-LTXR-54:desc-item-blank-opt", "input": "\\begin{itemize}\\item \\begin{description}\\item\n\n[a] x\\end{description}\\end{itemize}\n"},
        {"id": "I-LTXR-54:macro-img-blank", "input": "\\newcommand{\\m}{\\includegraphics\n\n[width=1cm]{a.png}}\\m\n"},
        {"id": "I-LTXR-54:macro-sec-blank", "input": "\\newcommand{\\m}{\\section\n\n[s]{t}}\\m\n"},
        {"id": "I-LTXR-54:macro-cite-blank", "input": "\\newcommand{\\m}{\\cite\n\n[p]{k}}\\m\n"},
        {"id": "I-LTXR-54:macro-fn-blank", "input": "\\newcommand{\\m}{\\footnote\n\n[1]{x}}\\m\n"},
    ]


def package_cases():
    return [
        # amsmath
        {"id": "pkg:amsmath:align-label", "input": "\\begin{align}\na &= b \\label{eq:1} \\\\\nc &= d \\nonumber\n\\end{align}\nSee \\eqref{eq:1}.\n"},
        {"id": "pkg:amsmath:gather-multline-flalign", "input": "\\begin{gather}a=1\\\\b=2\\end{gather}\n\\begin{multline*}x+y\\\\+z\\end{multline*}\n\\begin{flalign}a &= b\\end{flalign}\n"},
        {"id": "pkg:amsmath:subequations", "input": "\\begin{subequations}\n\\begin{align}a&=1\\\\b&=2\\end{align}\n\\end{subequations}\n"},
        {"id": "pkg:amsmath:numberwithin-tag", "input": "\\numberwithin{equation}{section}\n\\begin{equation}x=1\\tag{A}\\end{equation}\n"},
        {"id": "pkg:amsmath:operatorname-xrightarrow", "input": "$\\operatorname{argmax}_x f(x) \\xrightarrow{n\\to\\infty} 0$\n"},
        # graphicx
        {"id": "pkg:graphicx:opts", "input": "\\graphicspath{{figs/}{imgs/}}\n\\includegraphics[width=0.8\\textwidth,height=4cm,keepaspectratio,alt={A chart}]{plot.pdf}\n"},
        {"id": "pkg:graphicx:scale-rotate", "input": "\\scalebox{0.5}{\\includegraphics{a.png}} \\rotatebox{90}{text} \\resizebox{\\textwidth}{!}{box}\n"},
        # hyperref
        {"id": "pkg:hyperref:all", "input": "\\hypersetup{pdftitle={Doc},pdfauthor={Ada},pdfkeywords={a, b},colorlinks=true}\n\\hypertarget{t1}{Target} \\hyperlink{t1}{Go} \\hyperref[t1]{Ref} \\href{https://example.org/a_b#c}{Link} \\url{https://example.org/~u%20} \\nolinkurl{foo_bar} \\texorpdfstring{\\emph{TeX}}{PDF}\n"},
        {"id": "pkg:hyperref:4arg", "input": "\\hyperref{https://example.org}{cat}{name}{Text}\n"},
        # booktabs
        {"id": "pkg:booktabs:table", "input": "\\begin{table}[htbp]\n\\centering\n\\caption[Short]{Long caption}\\label{tab:1}\n\\begin{tabular}{lcr}\n\\toprule\nCol A & Col B & Col C \\\\\n\\cmidrule(lr){1-2}\\cmidrule(l){3-3}\n1 & 2 & 3 \\\\\n\\addlinespace[4pt]\n4 & 5 & 6 \\\\\n\\bottomrule\n\\end{tabular}\n\\end{table}\n"},
        # longtable
        {"id": "pkg:longtable:full", "input": "\\begin{longtable}{lp{0.5\\linewidth}}\n\\caption{Long}\\label{tab:lt}\\\\\n\\toprule\nK & V \\\\\n\\midrule\n\\endfirsthead\n\\toprule\nK & V \\\\\n\\midrule\n\\endhead\n\\midrule\n\\multicolumn{2}{r}{Continued}\\\\\n\\endfoot\n\\bottomrule\n\\endlastfoot\na & b \\\\\nc & d \\\\\n\\end{longtable}\n"},
        # xcolor
        {"id": "pkg:xcolor:all", "input": "\\definecolor{myblue}{RGB}{0,100,200}\n\\textcolor{red}{Red} \\textcolor[HTML]{00FF00}{Green} \\colorbox{yellow}{Box} \\fcolorbox{black}{white}{Frame} {\\color{blue} Blue text}\n"},
        # siunitx
        {"id": "pkg:siunitx:si-qty-num-ang", "input": "\\SI{1.5e-3}{\\kilo\\gram\\per\\metre\\cubed}, \\qty[per-mode=symbol]{9.81}{\\metre\\per\\second\\squared}, \\si{\\micro\\second}, \\num{1.23(4)e5}, \\num{3.14 +- 0.01}, \\ang{45;30;15}, \\SIrange{1}{5}{\\celsius}, \\SIlist{1;2;3}{\\metre}, \\numrange{10}{20}, \\numlist{1;2;3}\n"},
        {"id": "pkg:siunitx:unit-cmd", "input": "\\unit{\\kilo\\metre\\per\\hour} \\qtyrange{1}{2}{\\metre} \\qtylist{1;2;3}{\\second}\n"},
        # biblatex
        {"id": "pkg:biblatex:cites", "input": "\\addbibresource{a.bib}\n\\parencite[see][12]{k1} \\textcite[3]{k2} \\autocite{k3} \\footcite[4]{k4} \\citeauthor{k1} \\citeyear{k1} \\cites(Pre)(Post)[p1][s1]{k1}[s2]{k2} \\parencites{k1}{k2} \\textcites{k1}{k2} \\printbibliography[title={Works}]\n"},
        # natbib
        {"id": "pkg:natbib:cites", "input": "\\citep[see][p.~5]{k1} \\citet{k2} \\citealp{k3} \\citealt{k4} \\citeauthor*{k1} \\citeyearpar{k1} \\citep*{k1} \\citet*{k2} \\bibliographystyle{plainnat}\\bibliography{refs}\n"},
        # cleveref
        {"id": "pkg:cleveref:refs", "input": "\\section{Intro}\\label{sec:i}\nSee \\cref{sec:i}, \\Cref{sec:i}, \\cpageref{sec:i}, \\autoref{sec:i}, \\nameref{sec:i}, \\pageref{sec:i}, \\vref{sec:i}.\n"},
        # tikz
        {"id": "pkg:tikz:normal", "input": "Before\n\\begin{tikzpicture}[scale=0.5]\n\\draw (0,0) -- (1,1);\n\\end{tikzpicture}\nAfter\n"},
        {"id": "pkg:tikz:raw", "input": "Before\n\\begin{tikzpicture}[scale=0.5]\n\\draw (0,0) -- (1,1);\n\\end{tikzpicture}\nAfter\n", "from": "latex+raw_tex"},
        # listings
        {"id": "pkg:listings:env-inline", "input": "\\begin{lstlisting}[language=C++,numbers=left,caption={Cap},label=lst:1,firstnumber=10]\nint x = 0;\n\\end{lstlisting}\nInline \\lstinline[language=Python]|x + 1| and \\lstinline{a_b}.\n"},
        # minted
        {"id": "pkg:minted:env-inline", "input": "\\begin{minted}[linenos,firstnumber=5]{rust}\nfn main() {}\n\\end{minted}\nInline \\mintinline{python}|len(x)| and \\mintinline[fontsize=\\small]{c}{int a;}.\n"},
        # enumitem
        {"id": "pkg:enumitem:lists", "input": "\\begin{enumerate}[label=(\\roman*),start=3]\n\\item First\n\\item Second\n\\end{enumerate}\n\\begin{enumerate}[(a)]\n\\item Alpha\n\\end{enumerate}\n\\begin{itemize}[noitemsep]\n\\item Bullet\n\\end{itemize}\n"},
        # subcaption
        {"id": "pkg:subcaption:subfig-subtable", "input": "\\begin{figure}\n\\begin{subfigure}[b]{0.45\\textwidth}\n\\includegraphics{a.png}\n\\caption{Left}\\label{fig:l}\n\\end{subfigure}\n\\begin{subfigure}[b]{0.45\\textwidth}\n\\includegraphics{b.png}\n\\caption{Right}\\label{fig:r}\n\\end{subfigure}\n\\caption{Both}\\label{fig:both}\n\\end{figure}\n\\begin{table}\n\\begin{subtable}{0.5\\textwidth}\n\\begin{tabular}{ll}1&2\\\\\\end{tabular}\n\\caption{SubT}\n\\end{subtable}\n\\caption{MainT}\n\\end{table}\n"},
        # beamer
        {"id": "pkg:beamer:frame", "input": "\\documentclass{beamer}\n\\begin{document}\n\\begin{frame}{Slide Title}\n\\begin{itemize}\n\\item<1-> First \\alert<2>{important}\n\\item<2-> Second\n\\end{itemize}\n\\begin{block}{Note}Body\\end{block}\n\\begin{columns}\n\\begin{column}{0.5\\textwidth}Left\\end{column}\n\\begin{column}{0.5\\textwidth}Right\\end{column}\n\\end{columns}\n\\end{frame}\n\\end{document}\n"},
    ]


def run_suite(name, cases, show_all=False):
    want = latex_diff.run_oracle_batch(cases)
    got = latex_diff.run_weavon_batch(cases)
    passed = 0
    failed = []
    for c in cases:
        cid = c["id"]
        w = want[cid]
        g = got[cid]
        if w == g:
            passed += 1
        else:
            failed.append((c, w, g))
    print(f"[{name}] {passed}/{len(cases)} equal, {len(failed)} different")
    for c, w, g in failed:
        print(f"\nFAIL {c['id']} (from={c.get('from','latex')}, verbose={c.get('verbose',False)})")
        print(f"  input: {c['input']!r}")
        if w[0] != g[0]:
            print(f"  exit: want={w[0]} got={g[0]}")
        if w[1] != g[1]:
            print(f"  want stdout: {w[1]!r}")
            print(f"  got  stdout: {g[1]!r}")
        if w[2] != g[2]:
            print(f"  want stderr: {w[2]!r}")
            print(f"  got  stderr: {g[2]!r}")
    return len(failed)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("suite", choices=["issues", "packages", "both"])
    a = p.parse_args()
    fails = 0
    if a.suite in ("issues", "both"):
        fails += run_suite("issues", issue_cases())
    if a.suite in ("packages", "both"):
        fails += run_suite("packages", package_cases())
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
