use super::Case;

pub(super) const CASES: &[Case] = &[
    (
        r#"java/01-class"#,
        r#"java"#,
        false,
        r#"package com.example.app;
import java.util.List;
import static java.lang.Math.*;
/** Javadoc {@link X} @param a the a @return r */
@Override @SuppressWarnings("x")
public final class MyClass<T extends Comparable<T>> extends Base implements Runnable, java.io.Serializable {
  private static final int X = 0x1F + 077 + 0b101 + 1_000 + 10L + 1.5f + 2.0d + 1e3 + 'c' + '\n';
  protected volatile transient long y; native synchronized void m() throws Exception;
  public abstract strictfp double z(final String s, int... a);
  // line comment TODO
  /* block */
  String s = "str \" \t" + """
    text block
    """;
  void f() { if (a) return; else { for (int i = 0; i < 10; i++) { continue; } } while (true) break; do {} while (false);
    switch (x) { case 1 -> y; default: z; } try { throw new RuntimeException(); } catch (Exception | Error e) {} finally {}
    assert x : "m"; this.x = super.y; Object o = null; boolean b = true || false; var v = new int[]{1}; x instanceof String s2;
    System.out.println(o.toString()); Integer.parseInt("1"); List<String> l = new ArrayList<>(); Thread t; Math.max(1, 2);
    yield 1; record R(int a) {} sealed interface I permits A {} enum E { A, B } @interface Ann {} goto; const;
    x += 1; x >>>= 2; x = a ? b : c; lambda = (a, b) -> a + b; ref = String::valueOf;
  }
}"#,
        r#"kw	package
im	 com
op	.
im	example
op	.
im	app
op	;

kw	import
--	 
im	java
op	.
im	util
op	.
im	List
op	;

kw	import
--	 
kw	static
im	 java
op	.
im	lang
op	.
im	Math
op	.*;

co	/**
--	 Javadoc 
an	{@link
--	 X
an	}
co	 
an	@param
co	 
an	a
co	 
--	the a 
an	@return
--	 r 
co	*/

at	@Override
--	 
at	@SuppressWarnings
op	(
st	"x"
op	)

kw	public
--	 
dt	final
--	 
kw	class
--	 MyClass
op	<
--	T 
kw	extends
--	 
bu	Comparable
op	<
--	T
op	>>
--	 
kw	extends
--	 Base 
kw	implements
--	 
bu	Runnable
op	,
--	 java
op	.
fu	io
op	.
fu	Serializable
--	 
op	{

--	  
kw	private
--	 
dt	static
--	 
dt	final
--	 
dt	int
--	 X 
op	=
--	 
bn	0x1F
--	 
op	+
--	 
bn	077
--	 
op	+
--	 
bn	0b101
--	 
op	+
--	 
dv	1_000
--	 
op	+
--	 
dv	10L
--	 
op	+
--	 
fl	1.5f
--	 
op	+
--	 
fl	2.0d
--	 
op	+
--	 
fl	1e3
--	 
op	+
--	 
ch	'c'
--	 
op	+
--	 
ch	'\\n'
op	;

--	  
kw	protected
--	 
kw	volatile
--	 
kw	transient
--	 
dt	long
--	 y
op	;
--	 
kw	native
--	 
kw	synchronized
--	 
dt	void
--	 
fu	m
op	()
--	 
kw	throws
--	 
bu	Exception
op	;

--	  
kw	public
--	 
kw	abstract
--	 
kw	strictfp
--	 
dt	double
--	 
fu	z
op	(
dt	final
--	 
bu	String
--	 s
op	,
--	 
dt	int
kw	...
--	 a
op	);

--	  
co	// line comment 
al	TODO

--	  
co	/* block */

--	  
bu	String
--	 s 
op	=
--	 
st	"str 
sc	\\"
st	 
sc	\\t
st	"
--	 
op	+
--	 
st	"""

st	    text block

st	    """
op	;

--	  
dt	void
--	 
fu	f
op	()
--	 
op	{
--	 
cf	if
--	 
op	(
--	a
op	)
--	 
cf	return
op	;
--	 
cf	else
--	 
op	{
--	 
cf	for
--	 
op	(
dt	int
--	 i 
op	=
--	 
dv	0
op	;
--	 i 
op	<
--	 
dv	10
op	;
--	 i
op	++)
--	 
op	{
--	 
cf	continue
op	;
--	 
op	}
--	 
op	}
--	 
cf	while
--	 
op	(
kw	true
op	)
--	 
cf	break
op	;
--	 
cf	do
--	 
op	{}
--	 
cf	while
--	 
op	(
kw	false
op	);

--	    
cf	switch
--	 
op	(
--	x
op	)
--	 
op	{
--	 
cf	case
--	 
dv	1
--	 
op	->
--	 y
op	;
--	 
kw	default
op	:
--	 z
op	;
--	 
op	}
--	 
cf	try
--	 
op	{
--	 
cf	throw
--	 
kw	new
--	 
bu	RuntimeException
op	();
--	 
op	}
--	 
cf	catch
--	 
op	(
bu	Exception
--	 
op	|
--	 
bu	Error
--	 e
op	)
--	 
op	{}
--	 
cf	finally
--	 
op	{}

--	    
cf	assert
--	 x 
op	:
--	 
st	"m"
op	;
--	 
kw	this
op	.
fu	x
--	 
op	=
--	 
kw	super
op	.
fu	y
op	;
--	 
bu	Object
--	 o 
op	=
--	 
kw	null
op	;
--	 
dt	boolean
--	 b 
op	=
--	 
kw	true
--	 
op	||
--	 
kw	false
op	;
--	 
dt	var
--	 v 
op	=
--	 
kw	new
--	 
dt	int
op	[]{
dv	1
op	};
--	 x 
kw	instanceof
--	 
bu	String
--	 s2
op	;

--	    
bu	System
op	.
fu	out
op	.
fu	println
op	(
--	o
op	.
fu	toString
op	());
--	 
bu	Integer
op	.
fu	parseInt
op	(
st	"1"
op	);
--	 
bu	List
op	<
bu	String
op	>
--	 l 
op	=
--	 
kw	new
--	 
bu	ArrayList
op	<>();
--	 
bu	Thread
--	 t
op	;
--	 
bu	Math
op	.
fu	max
op	(
dv	1
op	,
--	 
dv	2
op	);

--	    
cf	yield
--	 
dv	1
op	;
--	 
kw	record
--	 
fu	R
op	(
dt	int
--	 a
op	)
--	 
op	{}
--	 
kw	sealed
--	 
kw	interface
--	 I 
kw	permits
--	 A 
op	{}
--	 
kw	enum
--	 E 
op	{
--	 A
op	,
--	 B 
op	}
--	 
at	@interface
--	 Ann 
op	{}
--	 
cf	goto
op	;
--	 
dt	const
op	;

--	    x 
op	+=
--	 
dv	1
op	;
--	 x 
op	>>>=
--	 
dv	2
op	;
--	 x 
op	=
--	 a 
op	?
--	 b 
op	:
--	 c
op	;
--	 lambda 
op	=
--	 
op	(
--	a
op	,
--	 b
op	)
--	 
op	->
--	 a 
op	+
--	 b
op	;
--	 ref 
op	=
--	 
bu	String
op	::
--	valueOf
op	;

--	  
op	}

op	}
"#,
    ),
    (
        r#"java/02-upstream-3534"#,
        r#"java"#,
        true,
        r#"public class MyClass"#,
        r#"kw	public
--	 
kw	class
--	 MyClass
"#,
    ),
    (
        r#"json/01-document"#,
        r#"json"#,
        false,
        r#"{
  "key": "value \" \n \/ \x",
  "num": 1, "neg": -2, "flt": 1.5, "exp": 1e10, "e2": -1.5E-3, "zero": 0, "lead": 01,
  "t": true, "f": false, "n": null, "T": True,
  "arr": [1, "a", {"b": [true]}, []],
  "obj": {}, "nested": {"x": {"y": 1}}
  // comment
  /* block */
  'single': 'q',
  unquoted: 1
}
[1, 2]
"top""#,
        r#"fu	{

--	  
dt	"key"
fu	:
--	 
st	"value 
ch	\\"
st	 
ch	\\n
st	 
ch	\\/
st	 
er	\\x
st	"
fu	,

--	  
dt	"num"
fu	:
--	 
dv	1
fu	,
--	 
dt	"neg"
fu	:
--	 
dv	-2
fu	,
--	 
dt	"flt"
fu	:
--	 
fl	1.5
fu	,
--	 
dt	"exp"
fu	:
--	 
dv	1e10
fu	,
--	 
dt	"e2"
fu	:
--	 
fl	-1.5E-3
fu	,
--	 
dt	"zero"
fu	:
--	 
dv	0
fu	,
--	 
dt	"lead"
fu	:
--	 
er	01
fu	,

--	  
dt	"t"
fu	:
--	 
kw	true
fu	,
--	 
dt	"f"
fu	:
--	 
kw	false
fu	,
--	 
dt	"n"
fu	:
--	 
kw	null
fu	,
--	 
dt	"T"
fu	:
--	 
er	True
fu	,

--	  
dt	"arr"
fu	:
--	 
ot	[
dv	1
ot	,
--	 
st	"a"
ot	,
--	 
fu	{
dt	"b"
fu	:
--	 
ot	[
kw	true
ot	]
fu	}
ot	,
--	 
ot	[]]
fu	,

--	  
dt	"obj"
fu	:
--	 
fu	{},
--	 
dt	"nested"
fu	:
--	 
fu	{
dt	"x"
fu	:
--	 
fu	{
dt	"y"
fu	:
--	 
dv	1
fu	}}

--	  
er	//
--	 
er	comment

--	  
er	/*
--	 
er	block
--	 
er	*/

--	  
er	'single':
--	 
er	'q'
fu	,

--	  
er	unquoted
fu	:
--	 
dv	1

fu	}

ot	[
dv	1
ot	,
--	 
dv	2
ot	]

st	"top"
"#,
    ),
    (
        r#"latex/01-document"#,
        r#"latex"#,
        false,
        r#"\documentclass[a4paper]{article}
\usepackage{amsmath,graphicx}
% comment TODO
\begin{document}
\section{Intro}\label{sec:intro}
Text \emph{em} \textbf{bold} \cite{key} \ref{sec:intro} \\ \& \% \$ \{ ~ -- ---
Inline $x^2 + \alpha$ and \(y\) and display \[ z = 1 \] and $$w$$.
\begin{equation}
  E = mc^2 \label{eq}
\end{equation}
\begin{align*} a &= b \end{align*}
\begin{verbatim}
raw \text
\end{verbatim}
\verb|x \y| \verb+z+
\newcommand{\foo}[1]{#1}
\def\bar{x}
\item \includegraphics[width=\linewidth]{a.png}
\begin{lstlisting}
code
\end{lstlisting}
\begin{minted}{python}
x = 1
\end{minted}
\begin{comment}
hidden
\end{comment}
\end{document}"#,
        r#"bu	\\documentclass
--	[a4paper]{
ex	article
--	}

bu	\\usepackage
--	{
ex	amsmath,graphicx
--	}

co	% comment 
al	TODO

kw	\\begin
--	{
ex	document
--	}

kw	\\section
--	{Intro}
kw	\\label
--	{
ex	sec:intro
--	}

--	Text 
fu	\\emph
--	{em} 
fu	\\textbf
--	{bold} 
kw	\\cite
--	{
ex	key
--	} 
kw	\\ref
--	{
ex	sec:intro
--	} 
fu	\\\\
--	 
fu	\\&
--	 
fu	\\%
--	 
fu	\\$
--	 
fu	\\{
--	 ~ -- ---

--	Inline 
ss	$x^2 + 
sc	\\alpha
ss	$
--	 and 
ss	\\(y\\)
--	 and display 
ss	\\[ z = 1 \\]
--	 and 
ss	$$w$$
--	.

kw	\\begin
--	{
ex	equation
--	}

ss	  E = mc^2 
sc	\\label
ss	{eq}

kw	\\end
--	{
ex	equation
--	}

kw	\\begin
--	{
ex	align*
--	}
ss	 a &= b 
kw	\\end
--	{
ex	align*
--	}

kw	\\begin
--	{
ex	verbatim
--	}

vs	raw \\text

kw	\\end
--	{
ex	verbatim
--	}

fu	\\verb
--	|x 
fu	\\y
--	| 
fu	\\verb+
--	z+

fu	\\newcommand
--	{
ex	\\foo
--	}[1]{#1}

fu	\\def\\bar
--	{x}

fu	\\item
--	 
bu	\\includegraphics
--	[width=
fu	\\linewidth
--	]{
ex	a.png
--	}

kw	\\begin
--	{
ex	lstlisting
--	}

vs	code

kw	\\end
--	{
ex	lstlisting
--	}

kw	\\begin
--	{
ex	minted
--	}{python}

--	x 
op	=
--	 
dv	1

kw	\\end
--	{
ex	minted
--	}

kw	\\begin
--	{
ex	comment
--	}

co	hidden

kw	\\end
--	{
ex	comment
--	}

kw	\\end
--	{
ex	document
--	}
"#,
    ),
    (
        r#"markdown/01-document"#,
        r#"markdown"#,
        false,
        r#"# Heading 1
## Heading 2 ##
Setext
======
Para *em* _em_ **strong** __strong__ ***both*** `code` ``co`de`` ~~strike~~ <http://auto.link> [link](http://x "t") [ref][r] ![img](a.png) <b>html</b> &amp; \* escaped
> quote *em*
> > nested
- item
* item2
+ item3
1. one
2) two
- [ ] task
    indented code
```python
x = 1
```
~~~
tilde
~~~
---
***
[r]: http://x.y "Title"
<!-- comment -->
| a | b |
|---|---|
[^1]: footnote
$math$
- **item** *x*"#,
        r#"fu	# Heading 1

fu	## Heading 2 ##

--	Setext

fu	======

--	Para *em* _em_ **strong** __strong__ ***both*** 
in	`code`
--	 
in	``co`de``
--	 ~~strike~~ 
ot	<http://auto.link>
--	 
co	[
ot	link
co	](http://x "t")
--	 
co	[
ot	ref
co	][r]
--	 
al	![img](a.png)
--	 
dt	<
kw	b
dt	>
--	html
dt	</
kw	b
dt	>
--	 
dv	&amp;
--	 
sc	\\*
--	 escaped

at	> quote *em*

at	> > nested

ss	- 
--	item

ss	* 
--	item2

ss	+ 
--	item3

ss	1. 
--	one

--	2) two

ss	- 
va	[ ]
--	 task

--	    indented code

in	```python

--	x 
op	=
--	 
dv	1

in	```

in	~~~

in	tilde

in	~~~

--	---

--	***

ot	[r]: http://x.y "Title"

co	<!-- comment -->

pp	|
--	 a 
pp	|
--	 b 
pp	|

pp	|---|---|

ot	[^1]: 
--	footnote

--	$math$

ss	- 
--	**item** *x*
"#,
    ),
    (
        r#"markdown/02-metadata"#,
        r#"markdown"#,
        false,
        r#"Title: x
Author: y

Later: z"#,
        r#"an	Title:
co	 x

an	Author:
co	 y


--	Later: z
"#,
    ),
    (
        r#"mermaid/01-frontmatter-lvl0text"#,
        r#"mermaid"#,
        false,
        r#"---
just text
title: T
- x
  y: z
---
flowchart TD"#,
        r#"co	---

at	just text

fu	title
kw	:
at	 T

kw	- 
at	x

at	  
fu	y
kw	:
at	 z

co	---

kw	flowchart
--	 
cn	TD
"#,
    ),
    (
        r#"mustache/01-css-rule-selector"#,
        r#"mustache"#,
        false,
        r#"<style>
p { color: red; margin: 0 auto !important; b: c d }
.a #b:hover::after, [href="x" i] > c { content: "a\"b"; width: calc(100% - 2px) }
@media screen and (max-width: 600px) { a { color: {{c}} } }
/* comment */ a { b: {{x}} }
{{#if a}} .x { } {{/if}}
a[x="{{y}}"] { }
</style>"#,
        r#"kw	<style>

--	p { 
kw	color
ch	:
--	 
cn	red
op	;
--	 
kw	margin
ch	:
--	 
dv	0
--	 
bu	auto
--	 
at	!important
op	;
--	 b
ch	:
--	 
dv	c d 
--	}

fu	.a
--	 
pp	#b
in	:hover::after
op	,
--	 
ex	[
ss	href
op	=
st	"x" 
op	i
ex	]
--	 
op	>
--	 c { 
kw	content
ch	:
--	 
st	"a
sc	\\"
st	b"
op	;
--	 
kw	width
ch	:
--	 
fu	calc(
dv	100
dt	%
--	 
op	-
--	 
dv	2
dt	px
fu	)
--	 }

im	@media
--	 
an	screen
--	 
kw	and
--	 
fu	(
kw	max-width
ch	:
--	 
dv	600
dt	px
fu	)
--	 { a { 
kw	color
ch	:
--	 {{
dv	c
--	}} } }

co	/* comment */
--	 a { b
ch	:
--	 {{
dv	x
--	}} }

fu	{{#if
--	 a
fu	}}
--	 
fu	.x
--	 { } 
fu	{{/if}}

--	a
ex	[
ss	x
op	=
st	"{{y}}"
ex	]
--	 { }

kw	</style>
"#,
    ),
    (
        r#"out-of-scope/90-escapes-statement-start"#,
        r#"python"#,
        false,
        r#"r'a.b*c+d?e[f]g(h)|i^j$k{1,2}\d\w\s\\ \. \q'
'a.b*c \. \d \q \a \b \f \v \0 \x41 \N{DASH} A \U00000041 \' \" \\ \
x'
b'\. \x41 \N{x}'
R'x.y' rb'x.y' br'x.y' u'\.' f'{x}\.' rf'{x}.y'
"a\.b" r"a.b" """a\.b""" r"""a.b""""#,
        r#"co	r'a.b*c+d?e[f]g(h)|i^j$k{1,2}
er	\\
co	d
er	\\
co	w
er	\\
co	s
ch	\\\\
co	 
er	\\
co	. 
er	\\
co	q'

co	'a.b*c 
er	\\
co	. 
er	\\
co	d 
er	\\
co	q 
ch	\\a
co	 
ch	\\b
co	 
ch	\\f
co	 
ch	\\v
co	 
ch	\\0
co	 
ch	\\x41
co	 
ch	\\N{DASH}
co	 A 
ch	\\U00000041
co	 
ch	\\'
co	 
ch	\\"
co	 
ch	\\\\
co	 
op	\\

co	x'

st	b'
er	\\
st	. 
ch	\\x41
st	 
er	\\
st	N{x}'

co	R'x.y'
--	 
vs	rb'x
dv	.
vs	y'
--	 
vs	br'x
dv	.
vs	y'
--	 
st	u'
er	\\
st	.'
--	 
ss	f'
sc	{
--	x
sc	}
er	\\
ss	.'
--	 
vs	rf'
sc	{
--	x
sc	}
dv	.
vs	y'

co	"a
er	\\
co	.b"
--	 
vs	r"a
dv	.
vs	b"
--	 
st	"""a
er	\\
st	.b"""
--	 
vs	r"""a
dv	.
vs	b"""
"#,
    ),
    (
        r#"out-of-scope/91-escapes-expression"#,
        r#"python"#,
        false,
        r#"x = r'a.b*c+d?e[f]g(h)|i^j$k{1,2}\d\w\s\\ \. \q \( \[ \* \n'
x = 'a.b*c \. \d \q \a \b \f \v \0 \x41 \N{DASH} \U00000041 \' \" \\ \( \8 \777'
x = b'\. \x41 \N{x} A'
x = f'\. {y}' + rf'\. .{y}*' + Rb'a.b' + u'\d'"#,
        r#"--	x 
op	=
--	 
vs	r'a
dv	.
vs	b
op	*
vs	c
op	+
vs	d
op	?
vs	e
pp	[f]
vs	g
kw	(
vs	h
kw	)
cf	|
vs	i
dv	^
vs	j
dv	$
vs	k
op	{1,2}
dv	\\d\\w\\s
ch	\\\\
vs	 
ch	\\.
vs	 
er	\\
vs	q 
ch	\\(
vs	 
ch	\\[
vs	 
ch	\\*
vs	 
ch	\\n
vs	'

--	x 
op	=
--	 
st	'a.b*c 
er	\\
st	. 
er	\\
st	d 
er	\\
st	q 
ch	\\a
st	 
ch	\\b
st	 
ch	\\f
st	 
ch	\\v
st	 
ch	\\0
st	 
ch	\\x41
st	 
ch	\\N{DASH}
st	 
ch	\\U00000041
st	 
ch	\\'
st	 
ch	\\"
st	 
ch	\\\\
st	 
er	\\
st	( 
er	\\
st	8 
ch	\\777
st	'

--	x 
op	=
--	 
st	b'
er	\\
st	. 
ch	\\x41
st	 
er	\\
st	N{x} A'

--	x 
op	=
--	 
ss	f'
er	\\
ss	. 
sc	{
--	y
sc	}
ss	'
--	 
op	+
--	 
vs	rf'
ch	\\.
vs	 
dv	.
sc	{
--	y
sc	}
op	*
vs	'
--	 
op	+
--	 
vs	Rb'a.b'
--	 
op	+
--	 
st	u'
er	\\
st	d'
"#,
    ),
    (
        r#"r/01-level0"#,
        r#"r"#,
        false,
        r#"# comment
x <- c(1, 2L, 3.5, 1e3, 0x1F, 1i, -1) ; y <<- 2; 3 -> z; w = 4
f <- function(a, b = 2, ...) { if (a > b) return(a) else NULL }
for (i in seq_len(10)) { next; break }; while (TRUE) {}; repeat {}
NA NA_integer_ NA_real_ NA_character_ TRUE FALSE T F NULL Inf NaN
"str \n \"q\"" 'single' r"(raw)" `back tick`
x %in% y; x %>% f(); a |> g(); x$name; x@slot; x[[1]]; x[1, ]; a::b; a:::c
a & b | c && d || !e; a == b; a != b; a <= b; a >= b; a + b - c * d / e ^ f; ~ x; ?help
library(stats); print(x); paste0("a", "b"); lapply(l, function(x) x); invisible(x)
mean(x, na.rm = TRUE); plot(x, main = "t")
\(x) x + 1
print; library; c; is.null(x); x.y_z(1); .hidden(1); f (x); `my fun`(1); 1.5e3; 1e-3; .5; 5.; 1L; 1.5L
x[a = 1]; f(a == 1); g(a=1); h(`a b` = 2); k("a" = 3); l(a
= 1)
'multi
line'
# TODO note
x = list(a = 1, b = c(d = 2))"#,
        r#"co	# comment

--	x 
ot	<-
--	 
fu	c
--	(
dv	1
--	, 
dv	2
dt	L
--	, 
fl	3.5
--	, 
dv	1
--	e3, 
dv	0
--	x1F, 
dv	1
dt	i
--	, 
sc	-
dv	1
--	) ; y 
ot	<<-
--	 
dv	2
--	; 
dv	3
--	 
ot	->
--	 z; w 
ot	=
--	 
dv	4

--	f 
ot	<-
--	 
cf	function
--	(a, 
at	b =
--	 
dv	2
--	, ...) { 
cf	if
--	 (a 
sc	>
--	 b) 
fu	return
--	(a) 
cf	else
--	 
cn	NULL
--	 }

cf	for
--	 (i 
cf	in
--	 
fu	seq_len
--	(
dv	10
--	)) { 
cf	next
--	; 
cf	break
--	 }; 
cf	while
--	 (
cn	TRUE
--	) {}; 
cf	repeat
--	 {}

cn	NA
--	 
cn	NA_integer_
--	 
cn	NA_real_
--	 
cn	NA_character_
--	 
cn	TRUE
--	 
cn	FALSE
--	 T F 
cn	NULL
--	 
cn	Inf
--	 
cn	NaN

st	"str 
sc	\\n
st	 
sc	\\"
st	q
sc	\\"
st	"
--	 
st	'single'
--	 r
st	"(raw)"
--	 
st	`
at	back tick
st	`

--	x 
sc	%in%
--	 y; x 
sc	%>%
--	 
fu	f
--	(); a 
sc	|>
--	 
fu	g
--	(); x
sc	$
--	name; x
sc	@
--	slot; x[[
dv	1
--	]]; x[
dv	1
--	, ]; a
sc	::
--	b; a
sc	:::
--	c

--	a 
sc	&
--	 b 
sc	|
--	 c 
sc	&&
--	 d 
sc	||
--	 
sc	!
--	e; a 
sc	==
--	 b; a 
sc	!=
--	 b; a 
sc	<=
--	 b; a 
sc	>=
--	 b; a 
sc	+
--	 b 
sc	-
--	 c 
sc	*
--	 d 
sc	/
--	 e 
sc	^
--	 f; 
sc	~
--	 x; ?help

fu	library
--	(stats); 
fu	print
--	(x); 
fu	paste0
--	(
st	"a"
--	, 
st	"b"
--	); 
fu	lapply
--	(l, 
cf	function
--	(x) x); 
fu	invisible
--	(x)

fu	mean
--	(x, 
at	na.rm =
--	 
cn	TRUE
--	); 
fu	plot
--	(x, 
at	main =
--	 
st	"t"
--	)

--	\\(x) x 
sc	+
--	 
dv	1

--	print; library; c; 
fu	is.null
--	(x); 
fu	x.y_z
--	(
dv	1
--	); 
fu	.hidden
--	(
dv	1
--	); 
fu	f
--	 (x); 
st	`
at	my fun
st	`
--	(
dv	1
--	); 
fl	1.5e3
--	; 
dv	1
--	e
sc	-
dv	3
--	; 
fl	.5
--	; 
fl	5.
--	; 
dv	1
dt	L
--	; 
fl	1.5
--	L

--	x[a 
ot	=
--	 
dv	1
--	]; 
fu	f
--	(a 
sc	==
--	 
dv	1
--	); 
fu	g
--	(
at	a=
dv	1
--	); 
fu	h
--	(
st	`
at	a b
st	`
--	 
ot	=
--	 
dv	2
--	); 
fu	k
--	(
st	"a"
--	 
ot	=
--	 
dv	3
--	); 
fu	l
--	(a

ot	=
--	 
dv	1
--	)

st	'multi

st	line'

co	# 
al	TODO
co	 note

--	x 
ot	=
--	 
fu	list
--	(
at	a =
--	 
dv	1
--	, 
at	b =
--	 
fu	c
--	(
at	d =
--	 
dv	2
--	))
"#,
    ),
    (
        r#"rdoc/01-level0-embed"#,
        r#"rdoc"#,
        false,
        r#"\examples{
if (x) { y <- 1 }
f <- function(a = 1) {
  "s" # c
}
x[[1]] %in% c(TRUE, NA)
}
\usage{f(x, na.rm = FALSE)}
text after"#,
        r#"cf	\\examples
op	{

cf	if
--	 (x) 
op	{
--	 y 
ot	<-
--	 
dv	1
--	 
op	}

--	f 
ot	<-
--	 
cf	function
--	(
at	a =
--	 
dv	1
--	) 
op	{

--	  
st	"s"
--	 
co	# c

op	}

--	x[[
dv	1
--	]] 
co	%in% c(TRUE, NA)

op	}

cf	\\usage
op	{
fu	f
--	(x, 
at	na.rm =
--	 
cn	FALSE
--	)
op	}

--	text after
"#,
    ),
];
