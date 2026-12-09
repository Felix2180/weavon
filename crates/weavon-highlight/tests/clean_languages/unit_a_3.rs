use super::Case;

pub(super) const CASES: &[Case] = &[
    (
        r#"rst/01-inline-and-blocks"#,
        r#"rst"#,
        false,
        r#"Title
=====

Paragraph with *emphasis*, **strong**, ``literal``, `interpreted`, `link <http://x>`_, ref_, `phrase ref`_, [1]_, [#]_, [CIT]_, |sub|, :role:`text`, :ref:`target`, `text`:role:, http://example.com, _`inline target`.

.. note:: Admonition text
   continued

.. code-block:: python

   x = 1

.. _target:

.. [1] Footnote

.. |sub| replace:: text

.. comment line
   more comment

..

* bullet
1. enum

:field: value

::

    literal block

Paragraph::

    literal"#,
        r#"--	Title

--	=====


--	Paragraph with *emphasis*, **strong**, 
dt	``literal``
--	, 
ot	`interpreted`, `link <http://x>`_
--	, 
ot	ref_
--	, 
ot	`phrase ref`_
--	, 
ot	[1]_
--	, [#]_, 
ot	[CIT]_
--	, 
fu	|sub|
--	, 
kw	:role:
dv	`text`
--	, 
kw	:ref:
dv	`target`
--	, 
dv	`text`
kw	:role:
--	, 
ot	http://example.com
--	, 
fu	_`inline target`
--	.


dt	.. note:: 
--	Admonition text

--	   continued


dt	.. code-block:: python


dt	   x = 1


dt	.. _target:


dt	.. [1] 
--	Footnote


dt	.. |sub| replace:: 
--	text


co	.. comment line

dt	   
co	more comment


co	..


--	* bullet

--	1. enum


fu	:field:
--	 value


dt	::


dt	    literal block


--	Paragraph
dt	::


dt	    literal
"#,
    ),
    (
        r#"ruby/01-program"#,
        r#"ruby"#,
        false,
        r#"require 'json'
require_relative "x"
module M; class C < B; include Enumerable; extend Forwardable
  attr_accessor :a, :b; attr_reader :c
  CONST = 1
  @ivar = 2; @@cvar = 3; $gvar = 4; $0; $stdout
  def initialize(a, b = 1, *args, key: 2, **opts, &blk)
    super; self; nil; true; false; __FILE__; __LINE__; __method__
  end
  def self.m = 1
  def method?; end; def method!; end; def ==(o); end
end; end
x = [1, 2.5, 1e3, 0x1F, 0b101, 0o17, 017, 1_000, 3r, 2i, ?a, ?\n]
h = { a: 1, "b" => 2, :c => 3, d: :sym, "e": 4 }
s = "dq #{x + 1} \n \t" + 'sq #{x} \'' + %q(pct q) + %Q[pct Q #{y}] + %w[a b] + %i[c d] + `cmd`
r = /re(gex)?\d+/i; r2 = %r{a/b}x
if x then y elsif z then w else v end; unless a; end; while b do end; until c; end
case x when 1 then :a when 2..3 then :b else :c end
for i in 1..10 do next; break; redo; retry; end
begin; raise "e"; rescue StandardError => e; ensure; end
x.each { |i| puts i }; x.map do |j| j * 2 end; yield 1; block_given?
lambda { |a| a }; -> (b) { b }; proc {}; loop do end
a && b || !c and d or not e; a <=> b; a =~ /x/; a !~ b; a ** 2; a += 1; a ||= 2; a &&= 3
a.b.c; A::B; A::c; obj&.meth; defined?(x); alias new old; undef m
Foo.bar; Foo; Foo::Bar; FOO.bar; Asciidoctor.convert_file 'x', 'doc.adoc'
puts <<~EOS
  heredoc #{x}
EOS
p <<-'RAW'
  raw #{x}
  RAW
# comment TODO
=begin
block comment
=end
__END__
data"#,
        r#"fu	require
--	 
vs	'json'

fu	require_relative
--	 
st	"x"

cf	module
--	 
cn	M
--	; 
cf	class
--	 
cn	C
--	 
op	<
--	 
cn	B
--	; 
fu	include
--	 
dt	Enumerable
--	; 
fu	extend
--	 
dt	Forwardable

--	  
ot	attr_accessor
--	 
wa	:a
--	, 
wa	:b
--	; 
ot	attr_reader
--	 
wa	:c

--	  
cn	CONST
--	 
op	=
--	 
dv	1

--	  
ot	@ivar
--	 
op	=
--	 
dv	2
--	; 
ot	@@cvar
--	 
op	=
--	 
dv	3
--	; 
va	$gvar
--	 
op	=
--	 
dv	4
--	; 
va	$0
--	; 
va	$stdout

--	  
cf	def
--	 initialize(a, b 
op	=
--	 
dv	1
--	, 
op	*
--	args, 
wa	key:
--	 
dv	2
--	, 
op	**
--	opts, 
op	&
--	blk)

--	    
dv	super
--	; 
dv	self
--	; 
dv	nil
--	; 
dv	true
--	; 
dv	false
--	; 
dv	__FILE__
--	; 
dv	__LINE__
--	; __method__

--	  
cf	end

--	  
cf	def
--	 
dv	self
at	.m
--	 
op	=
--	 
dv	1

--	  
cf	def
--	 method?; 
cf	end
--	; 
cf	def
--	 method!; 
cf	end
--	; 
cf	def
--	 
op	==
--	(o); 
cf	end

cf	end
--	; 
cf	end

--	x 
op	=
--	 
kw	[
dv	1
--	, 
fl	2.5
--	, 
fl	1e3
--	, 
bn	0x1F
--	, 
bn	0b101
--	, 
bn	0o17
--	, 
bn	017
--	, 
dv	1_000
--	, 
dv	3
bu	r
--	, 
dv	2
bu	i
--	, 
sc	?
ch	a
--	, 
sc	?\\n
kw	]

--	h 
op	=
--	 
op	{
--	 
wa	a:
--	 
dv	1
--	, 
st	"b"
--	 
op	=>
--	 
dv	2
--	, 
wa	:c
--	 
op	=>
--	 
dv	3
--	, 
wa	d:
--	 
wa	:sym
--	, 
st	"e"
wa	:
--	 
dv	4
--	 
op	}

--	s 
op	=
--	 
st	"dq 
sc	#{
--	x 
op	+
--	 
dv	1
sc	}
st	 
sc	\\n
st	 
sc	\\t
st	"
--	 
op	+
--	 
vs	'sq #{x} 
st	\\'
vs	'
--	 
op	+
--	 
ot	%q(
vs	pct q
ot	)
--	 
op	+
--	 
ot	%Q[
st	pct Q 
sc	#{
--	y
sc	}
ot	]
--	 
op	+
--	 
ot	%w[
vs	a b
ot	]
--	 
op	+
--	 
ot	%i[
vs	c d
ot	]
--	 
op	+
--	 
in	`cmd`

--	r 
op	=
--	 
ss	/re(gex)?
sc	\\d
ss	+/i
--	; r2 
op	=
--	 
ot	%r{
st	a/b
ot	}
ss	x

cf	if
--	 x 
cf	then
--	 y 
cf	elsif
--	 z 
cf	then
--	 w 
cf	else
--	 v 
cf	end
--	; 
cf	unless
--	 a; 
cf	end
--	; 
cf	while
--	 b 
cf	do
--	 
cf	end
--	; 
cf	until
--	 c; 
cf	end

cf	case
--	 x 
cf	when
--	 
dv	1
--	 
cf	then
--	 
wa	:a
--	 
cf	when
--	 
dv	2
op	..
dv	3
--	 
cf	then
--	 
wa	:b
--	 
cf	else
--	 
wa	:c
--	 
cf	end

cf	for
--	 i 
cf	in
--	 
dv	1
op	..
dv	10
--	 
cf	do
--	 
cf	next
--	; 
cf	break
--	; 
cf	redo
--	; 
cf	retry
--	; 
cf	end

cf	begin
--	; 
fu	raise
--	 
st	"e"
--	; 
cf	rescue
--	 
dt	StandardError
--	 
op	=>
--	 e; 
cf	ensure
--	; 
cf	end

--	x
at	.each
--	 
op	{
--	 
op	|
--	i
op	|
--	 
fu	puts
--	 i 
op	}
--	; x
at	.map
--	 
cf	do
--	 
op	|
--	j
op	|
--	 j 
op	*
--	 
dv	2
--	 
cf	end
--	; 
cf	yield
--	 
dv	1
--	; 
fu	block_given?

fu	lambda
--	 
op	{
--	 
op	|
--	a
op	|
--	 a 
op	}
--	; 
op	->
--	 (b) 
op	{
--	 b 
op	}
--	; 
fu	proc
--	 
op	{}
--	; 
fu	loop
--	 
cf	do
--	 
cf	end

--	a 
op	&&
--	 b 
op	||
--	 
op	!
--	c 
cf	and
--	 d 
cf	or
--	 
cf	not
--	 e; a 
op	<=>
--	 b; a 
op	=~
--	 
ss	/x/
--	; a 
op	!~
--	 b; a 
op	**
--	 
dv	2
--	; a 
op	+=
--	 
dv	1
--	; a 
op	||=
--	 
dv	2
--	; a 
op	&&=
--	 
dv	3

--	a
at	.b.c
--	; 
cn	A
op	::
cn	B
--	; 
cn	A
op	::
at	c
--	; obj
op	&
at	.meth
--	; 
cf	defined?
--	(x); 
kw	alias
--	 new old; 
kw	undef
--	 m

dt	Foo
at	.bar
--	; 
dt	Foo
--	; 
dt	Foo
op	::
dt	Bar
--	; 
cn	FOO
at	.bar
--	; 
dt	Asciidoctor
at	.convert_file
--	 
ch	'x'
--	, 
vs	'doc.adoc'

fu	puts
--	 
op	<<~
cn	EOS

--	  heredoc 
co	#{x}

cn	EOS

fu	p
--	 
op	<<-
vs	'RAW'

--	  raw 
co	#{x}

--	  
cn	RAW

co	# comment 
al	TODO

co	=begin

co	block comment

co	=end

cf	__END__

--	data
"#,
    ),
    (
        r#"toml/01-document"#,
        r#"toml"#,
        false,
        r#"# comment
title = "TOML \"Example\" \t"
[owner]
name = 'literal'
dob = 1979-05-27T07:32:00-08:00
date = 1979-05-27
time = 07:32:00
[database]
ports = [ 8000, 8001, 8002 ]
enabled = true
neg = -1_000
hex = 0xDEAD_BEEF
oct = 0o755
bin = 0b1101
flt = 3.1415
exp = 5e+22
inf = inf
nan = -nan
inline = { x = 1, y = "two" }
"quoted key" = 1
dotted.key.name = 2
'single' = 3
[[products]]
name = "Hammer"
[tool.ruff]
multi = """
Roses are red
Violets are blue"""
lit = '''
raw \n text'''
key = "value" # trailing comment
bad = value
[a.b."c d"]
x=1"#,
        r#"co	# comment

dt	title
--	 
op	=
--	 
st	"TOML 
sc	\\"
st	Example
sc	\\"
st	 
sc	\\t
st	"

kw	[owner]

dt	name
--	 
op	=
--	 
st	'
vs	literal
st	'

dt	dob
--	 
op	=
--	 
bn	1979-05-27T07:32:00-08:00

dt	date
--	 
op	=
--	 
bn	1979-05-27

dt	time
--	 
op	=
--	 
bn	07:32:00

kw	[database]

dt	ports
--	 
op	=
--	 
op	[
--	 
dv	8000
op	,
--	 
dv	8001
op	,
--	 
dv	8002
--	 
op	]

dt	enabled
--	 
op	=
--	 
cn	true

dt	neg
--	 
op	=
--	 
dv	-1_000

dt	hex
--	 
op	=
--	 
dv	0xDEAD_BEEF

dt	oct
--	 
op	=
--	 
dv	0o755

dt	bin
--	 
op	=
--	 
dv	0b1101

dt	flt
--	 
op	=
--	 
fl	3.1415

dt	exp
--	 
op	=
--	 
fl	5e+22

dt	inf
--	 
op	=
--	 
fl	inf

dt	nan
--	 
op	=
--	 
fl	-nan

dt	inline
--	 
op	=
--	 
op	{ 
dt	x
op	 =
--	 
dv	1
op	, 
dt	y
op	 =
--	 
st	"two"
op	 }

dt	"quoted key"
--	 
op	=
--	 
dv	1

dt	dotted.key.name
--	 
op	=
--	 
dv	2

dt	'single'
--	 
op	=
--	 
dv	3

kw	[[products]]

dt	name
--	 
op	=
--	 
st	"Hammer"

kw	[tool.ruff]

dt	multi
--	 
op	=
--	 
st	"""

st	Roses are red

st	Violets are blue"""

dt	lit
--	 
op	=
--	 
st	'''

vs	raw \\n text
st	'''

dt	key
--	 
op	=
--	 
st	"value"
--	 
co	# trailing comment

dt	bad
--	 
op	=
--	 
dt	value

kw	[a.b."
dt	c d"
kw	]

dt	x
op	=
dv	1
"#,
    ),
    (
        r#"xml/01-document"#,
        r#"xml"#,
        false,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE root SYSTEM "r.dtd" [ <!ENTITY e "v"> <!ELEMENT a (#PCDATA)> ]>
<!-- comment TODO -->
<root xmlns:x="u" a="1" b='2'>
  <x:elem attr = "v">text &amp; &#169; &#x41; &bad &e;</x:elem>
  <![CDATA[ <raw> & ]]>
  <?pi target data?>
  <empty/>
  <_u.n-d>t</_u.n-d>
  < bad>
  <a attr>x</a>
  <b a="1"c="2"/>
</root>"#,
        r#"fu	<?xml
--	 
ot	version=
st	"1.0"
--	 
ot	encoding=
st	"UTF-8"
fu	?>

dt	<!DOCTYPE
--	 
dt	root
--	 SYSTEM "r.dtd" 
dt	[
--	 
dt	<!ENTITY
--	 
dt	e
--	 
st	"v"
dt	>
--	 
dt	<!ELEMENT
--	 
dt	a
--	 (#PCDATA)
dt	>
--	 
dt	]>

co	<!-- comment 
al	TODO
co	 -->

--	<
kw	root
--	 
ot	xmlns:x=
st	"u"
--	 
ot	a=
st	"1"
--	 
ot	b=
st	'2'
--	>

--	  <
kw	x:elem
--	 
ot	attr
--	 
ot	=
--	 
st	"v"
--	>text 
dv	&amp;
--	 
dv	&#169;
--	 
dv	&#x41;
--	 
er	&
--	bad 
dv	&e;
--	</
kw	x:elem
--	>

--	  
bn	<![CDATA[
--	 <raw> & 
bn	]]>

--	  
fu	<?pi
--	 target data
fu	?>

--	  <
kw	empty
--	/>

--	  <
kw	_u.n-d
--	>t</
kw	_u.n-d
--	>

--	  
er	<
--	 bad>

--	  <
kw	a
--	 
ot	attr
er	>
--	x</
kw	a
--	>

--	  <
kw	b
--	 
ot	a=
st	"1"
ot	c=
st	"2"
--	/>

--	</
kw	root
--	>
"#,
    ),
    (
        r#"yaml/01-document"#,
        r#"yaml"#,
        false,
        r#"%YAML 1.2
---
# comment
key: value
num: 1
float: 1.5
neg: -2
hex: 0x1F
bool: true
nul: null
tilde: ~
str: "double \n quoted"
sq: 'single ''q'''
list:
  - a
  - b: c
    d: e
  - [x, y, "z"]
  - {k: v, k2: 'v2'}
anchor: &anc value
ref: *anc
merge:
  <<: *anc
tagged: !!str 123
custom: !mytag x
multi: |
  line one
  line two
folded: >-
  folded text
key with spaces: v
"quoted key": v
? complex key
: complex value
url: http://x.y/z#frag
time: 2001-12-14t21:59:43.10-05:00
empty:"#,
        r#"pp	%YAML 1.2

pp	---

co	# comment

fu	key
kw	:
at	 value

fu	num
kw	:
at	 
dv	1

fu	float
kw	:
at	 
fl	1.5

fu	neg
kw	:
at	 
dv	-2

fu	hex
kw	:
at	 
dv	0x1F

fu	bool
kw	:
at	 
ch	true

fu	nul
kw	:
at	 
ch	null

fu	tilde
kw	:
at	 
ch	~

fu	str
kw	:
at	 
st	"double 
sc	\\n
st	 quoted"

fu	sq
kw	:
at	 
st	'single 
sc	''
st	q
sc	''
st	'

fu	list
kw	:

at	  
kw	- 
at	a

at	  
kw	- 
fu	b
kw	:
at	 c

at	    
fu	d
kw	:
at	 e

at	  
kw	- [
at	x
kw	,
at	 
ch	y
kw	,
at	 
st	"z"
kw	]

at	  
kw	- {
fu	k
kw	:
fu	 
at	v
kw	,
at	 
fu	k2
kw	:
fu	 
st	'v2'
kw	}

fu	anchor
kw	:
at	 
ot	&anc
at	 value

fu	ref
kw	:
at	 
ot	*anc

fu	merge
kw	:

at	  
fu	<<
kw	:
at	 
ot	*anc

fu	tagged
kw	:
at	 
ot	!!str
at	 
dv	123

fu	custom
kw	:
at	 
ot	!mytag
at	 x

fu	multi
kw	:
at	 
ch	|

at	  line one

at	  line two

fu	folded
kw	:
at	 
ch	>-

at	  folded text

fu	key with spaces
kw	:
at	 v

fu	"quoted key"
kw	:
at	 v

kw	? 
fu	complex key

kw	: 
at	complex value

fu	url
kw	:
at	 http://x.y/z#frag

fu	time
kw	:
at	 
bn	2001-12-14t21:59:43.10-05:00

fu	empty
kw	:
"#,
    ),
    (
        r#"yaml/02-plain-and-flow"#,
        r#"yaml"#,
        false,
        r#"just text here
plain: text with: colon and # not comment
k: v # comment
k2: "s" # c
- item
-item
k3:v3
 indented: x
k4:   spaced
k5: 'a
  b'
k6: [a, [b, c], {d: e}]
k7: {a: [1, 2], b: {c: d}}
k8: yes no on off True FALSE Null NULL ~ .inf
k9: 2020-01-01 2020-1-1"#,
        r#"at	just text here

fu	plain
kw	:
at	 text with
er	: 
at	colon and
co	 # not comment

fu	k
kw	:
at	 v
co	 # comment

fu	k2
kw	:
at	 
st	"s"
at	 
co	# c

kw	- 
at	item

at	-item

at	k3:v3

at	 
fu	indented
kw	:
at	 x

fu	k4
kw	:
at	   spaced

fu	k5
kw	:
at	 
st	'a

st	  b'

fu	k6
kw	:
at	 
kw	[
at	a
kw	,
at	 
kw	[
at	b
kw	,
at	 c
kw	],
at	 
kw	{
fu	d
kw	:
fu	 
at	e
kw	}]

fu	k7
kw	:
at	 
kw	{
fu	a
kw	:
fu	 
kw	[
dv	1
kw	,
at	 
dv	2
kw	],
at	 
fu	b
kw	:
fu	 
kw	{
fu	c
kw	:
fu	 
at	d
kw	}}

fu	k8
kw	:
at	 yes no on off True FALSE Null NULL ~ .inf

fu	k9
kw	:
at	 2020-01-01 2020-1-1
"#,
    ),
    (
        r#"orgmode/embed-yaml"#,
        r#"orgmode"#,
        false,
        r#"#+BEGIN_SRC yaml
key: value
#+END_SRC
after *bold*"#,
        r#"in	#+BEGIN_SRC yaml

fu	key
kw	:
at	 value

co	#+END_SRC

at	after *bold*
"#,
    ),
    (
        r#"orgmode/embed-ruby"#,
        r#"orgmode"#,
        false,
        r#"#+BEGIN_SRC ruby
def f(x) = puts "a#{x}"
#+END_SRC
after *bold*"#,
        r#"in	#+BEGIN_SRC ruby

cf	def
--	 f(x) 
op	=
--	 
fu	puts
--	 
st	"a
sc	#{
--	x
sc	}
st	"

in	#+END_SRC

--	after *bold*
"#,
    ),
    (
        r#"c-cpp C inline: #define"#,
        r#"C"#,
        true,
        r#"#define"#,
        r#"pp	#define
"#,
    ),
    (
        r#"c-cpp C inline: my_align_as(X)"#,
        r#"C"#,
        true,
        r#"my_align_as(X)"#,
        r#"--	my_align_as
op	(
--	X
op	)
"#,
    ),
    (
        r#"c-cpp C inline: ()"#,
        r#"C"#,
        true,
        r#"()"#,
        r#"op	()
"#,
    ),
    (
        r#"c-cpp C inline: []"#,
        r#"C"#,
        true,
        r#"[]"#,
        r#"op	[]
"#,
    ),
    (
        r#"c-cpp C inline: {}"#,
        r#"C"#,
        true,
        r#"{}"#,
        r#"op	{}
"#,
    ),
    (
        r#"c-cpp C++ inline: #define"#,
        r#"C++"#,
        true,
        r#"#define"#,
        r#"pp	#define
"#,
    ),
    (
        r#"c-cpp C++ inline: my_align_as(X)"#,
        r#"C++"#,
        true,
        r#"my_align_as(X)"#,
        r#"--	my_align_as
op	(
--	X
op	)
"#,
    ),
    (
        r#"c-cpp C++ inline: ()"#,
        r#"C++"#,
        true,
        r#"()"#,
        r#"op	()
"#,
    ),
    (
        r#"c-cpp C++ inline: []"#,
        r#"C++"#,
        true,
        r#"[]"#,
        r#"op	[]
"#,
    ),
    (
        r#"c-cpp C++ inline: {}"#,
        r#"C++"#,
        true,
        r#"{}"#,
        r#"op	{}
"#,
    ),
    (
        r#"go/w10-probe"#,
        r#"go"#,
        false,
        r#"// Package main is a doc comment. TODO: fix
/* block
   comment */
package main

import (
	"fmt"
	str "strings"
)

type Point struct {
	X, Y int `json:"x"`
}

type Shape interface{ Area() float64 }

const Pi = 3.14
var big = 1_000_000 + 0x1F + 0o17 + 017 + 0b101 + 1.5e-3 + 2i + 'a' + '\n' + '\x41'

func (p *Point) Move(dx int) (int, error) {
	if p == nil { return 0, nil }
	for i := range 10 { defer fmt.Println(i) }
	switch x := dx; { case x > 0: fallthrough; default: break }
	go func() { select {} }()
	ch := make(chan<- string, 3)
	s := `raw
string` + "esc\t\"q\" %d %v"
	_ = append([]byte(s), str.ToUpper("x")...)
	var b bool = true && !false || iota == 0
	goto end
end:
	panic(len(s) + cap(ch) + copy(nil, nil))
	return int(uint8(rune(dx))), fmt.Errorf("e")
}"#,
        r#"co	// Package main is a doc comment. 
al	TODO
co	: fix

co	/* block

co	   comment */

kw	package
--	 main


kw	import
--	 
op	(

--	\t
st	"fmt"

--	\tstr 
st	"strings"

op	)


kw	type
--	 Point 
kw	struct
--	 
op	{

--	\tX
op	,
--	 Y 
dt	int
--	 
st	`json:"x"`

op	}


kw	type
--	 Shape 
kw	interface
op	{
--	 Area
op	()
--	 
dt	float64
--	 
op	}


kw	const
--	 Pi 
op	=
--	 
fl	3.14

kw	var
--	 big 
op	=
--	 
dv	1_000_000
--	 
op	+
--	 
bn	0x1F
--	 
op	+
--	 
bn	0o17
--	 
op	+
--	 
bn	017
--	 
op	+
--	 
bn	0b101
--	 
op	+
--	 
fl	1.5e-3
--	 
op	+
--	 
dv	2
bu	i
--	 
op	+
--	 
ch	'a'
--	 
op	+
--	 
ch	'\\n'
--	 
op	+
--	 
ch	'\\x41'


kw	func
--	 
op	(
--	p 
op	*
--	Point
op	)
--	 Move
op	(
--	dx 
dt	int
op	)
--	 
op	(
dt	int
op	,
--	 
dt	error
op	)
--	 
op	{

--	\t
cf	if
--	 p 
op	==
--	 
ot	nil
--	 
op	{
--	 
cf	return
--	 
dv	0
op	,
--	 
ot	nil
--	 
op	}

--	\t
cf	for
--	 i 
op	:=
--	 
kw	range
--	 
dv	10
--	 
op	{
--	 
cf	defer
--	 fmt
op	.
--	Println
op	(
--	i
op	)
--	 
op	}

--	\t
cf	switch
--	 x 
op	:=
--	 dx
op	;
--	 
op	{
--	 
cf	case
--	 x 
op	>
--	 
dv	0
op	:
--	 
cf	fallthrough
op	;
--	 
cf	default
op	:
--	 
cf	break
--	 
op	}

--	\t
cf	go
--	 
kw	func
op	()
--	 
op	{
--	 
cf	select
--	 
op	{}
--	 
op	}()

--	\tch 
op	:=
--	 
bu	make
op	(
kw	chan
op	<-
--	 
dt	string
op	,
--	 
dv	3
op	)

--	\ts 
op	:=
--	 
st	`raw

st	string`
--	 
op	+
--	 
st	"esc
ch	\\t\\"
st	q
ch	\\"
st	 %d %v"

--	\t_ 
op	=
--	 
bu	append
op	([]
dt	byte
op	(
--	s
op	),
--	 str
op	.
--	ToUpper
op	(
st	"x"
op	)...)

--	\t
kw	var
--	 b 
dt	bool
--	 
op	=
--	 
ot	true
--	 
op	&&
--	 
op	!
ot	false
--	 
op	||
--	 
ot	iota
--	 
op	==
--	 
dv	0

--	\t
cf	goto
--	 end

--	end
op	:

--	\t
bu	panic
op	(
bu	len
op	(
--	s
op	)
--	 
op	+
--	 
bu	cap
op	(
--	ch
op	)
--	 
op	+
--	 
bu	copy
op	(
ot	nil
op	,
--	 
ot	nil
op	))

--	\t
cf	return
--	 
dt	int
op	(
dt	uint8
op	(
dt	rune
op	(
--	dx
op	))),
--	 fmt
op	.
--	Errorf
op	(
st	"e"
op	)

op	}

"#,
    ),
];
