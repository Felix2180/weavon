use super::Case;

pub(super) const CASES: &[Case] = &[
    (
        r#"scss/w10-probe"#,
        r#"scss"#,
        false,
        r#"// line comment TODO
/* block */
@use "sass:math";
@import 'base', 'theme';
$primary: #3a0ca3 !default;
$map: (key: value, other: 10px);
%placeholder { color: red; }
@mixin flex($dir: row) { display: flex; flex-direction: $dir; }
.card {
  @include flex(column);
  @extend %placeholder;
  width: math.div(100%, 3);
  margin: 0 auto 1.5em -2px;
  &:hover > .title::before { color: darken($primary, 10%); content: "\201C"; }
  #{$prop}-left: 1rem;
  @media screen and (max-width: 600px) { padding: calc(1rem + 2vw); }
  @if $dir == row { gap: 1px; } @else { gap: 2px; }
  @each $k, $v in $map { .#{$k} { width: $v; } }
  @function double($n) { @return $n * 2; }
  background: url(img.png) no-repeat, rgba(0, 0, 0, .5) !important;
}"#,
        r#"co	// line comment 
al	TODO

co	/* block */

im	@use
--	 
st	"sass:math"
op	;

im	@import
--	 
st	'base'
--	, 
st	'theme'
op	;

va	$primary
ch	:
--	 
cn	#3a0ca3
--	 
at	!default
op	;

va	$map
ch	:
--	 (key: value
op	,
--	 other: 
dv	10
dt	px
--	)
op	;

bu	%placeholder
--	 { 
kw	color
ch	:
--	 
cn	red
op	;
--	 }

im	@mixin
--	 
fu	flex(
va	$dir
ch	:
--	 
dv	row
fu	)
--	 { 
kw	display
ch	:
--	 
dv	flex
op	;
--	 
kw	flex-direction
ch	:
--	 
va	$dir
op	;
--	 }

fu	.card
--	 {

--	  
im	@include
--	 
fu	flex(
dv	column
fu	)
op	;

--	  
im	@extend
--	 
bu	%placeholder
op	;

--	  
kw	width
ch	:
--	 math.
fu	div(
dv	100
dt	%
op	,
--	 
dv	3
fu	)
op	;

--	  
kw	margin
ch	:
--	 
dv	0
--	 
bu	auto
--	 
dv	1.5
dt	em
--	 
op	-
dv	2
dt	px
op	;

--	  
op	&
in	:hover
--	 
op	>
--	 
fu	.title
in	::before
--	 { 
kw	color
ch	:
--	 
fu	darken(
va	$primary
op	,
--	 
dv	10
dt	%
fu	)
op	;
--	 
kw	content
ch	:
--	 
st	"
sc	\\201C
st	"
op	;
--	 }

--	  
op	#{
va	$prop
op	}
--	-left
ch	:
--	 
dv	1
dt	rem
op	;

--	  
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
--	 { 
kw	padding
ch	:
--	 
fu	calc(
dv	1
dt	rem
--	 
op	+
--	 
dv	2
dt	vw
fu	)
op	;
--	 }

--	  
im	@if
--	 
va	$dir
--	 
op	==
--	 row { 
kw	gap
ch	:
--	 
dv	1
dt	px
op	;
--	 } 
im	@else
--	 { 
kw	gap
ch	:
--	 
dv	2
dt	px
op	;
--	 }

--	  
im	@each
--	 
va	$k
--	, 
va	$v
--	 
kw	in
--	 
va	$map
--	 { 
fu	.
op	#{
va	$k
op	}
--	 { 
kw	width
ch	:
--	 
va	$v
op	;
--	 } }

--	  
im	@function
--	 
fu	double(
va	$n
fu	)
--	 { 
im	@return
--	 
va	$n
--	 
op	*
--	 
dv	2
op	;
--	 }

--	  
kw	background
ch	:
--	 
fu	url(
st	img.png
fu	)
--	 
dv	no-repeat
op	,
--	 
fu	rgba(
dv	0
op	,
--	 
dv	0
op	,
--	 
dv	0
op	,
--	 
dv	.5
fu	)
--	 
at	!important
op	;

--	}

"#,
    ),
    (
        r#"orgmode/w10-cmake"#,
        r#"orgmode"#,
        false,
        r#"#+BEGIN_SRC cmake
set(WaveTenProbeMarker 1)
message(STATUS "ready")
#+END_SRC"#,
        r#"in	#+BEGIN_SRC cmake

kw	set
--	(WaveTenProbeMarker 1)

kw	message
--	(
ot	STATUS
--	 
st	"ready"
--	)

in	#+END_SRC

"#,
    ),
    (
        r#"sass/w10-scss-lists"#,
        r#"sass"#,
        false,
        r#"@page :first
  margin: 1cm
@media print
  a:hover::before
    content: attr(title)
    display: inherit
    background: none
    font: initial
    value: null true false
    border:
      radius: 1px
    -ms-filter: none
    -webkit-text-size-adjust: 100%
    -webkit-appearance: none
    border-top-left-radius: 1px
    color: transparent
@media screen and (min-width: 1px)
  a:link
    color: red"#,
        r#"im	@page
--	 :
dv	first

--	  
kw	margin
--	: 
dv	1
dt	cm

im	@media
--	 
dv	print

--	  a
in	:hover::before

--	    
kw	content
--	: 
fu	attr(
--	title
fu	)

--	    
kw	display
--	: 
bu	inherit

--	    
kw	background
--	: 
dv	none

--	    
kw	font
--	: 
bu	initial

--	    
kw	value
--	: 
bu	null
--	 
bu	true
--	 
bu	false

--	    
kw	border
--	:

--	      
kw	radius
--	: 
dv	1
dt	px

--	    -ms-filter: 
dv	none

--	    -webkit-text-size-adjust: 
dv	100
dt	%

--	    -webkit-appearance: 
dv	none

--	    
kw	border-top-left-radius
--	: 
dv	1
dt	px

--	    
kw	color
--	: 
dv	transparent

im	@media
--	 
dv	screen
--	 
kw	and
--	 (
kw	min-width
--	: 
dv	1
dt	px
--	)

--	  a
in	:link

--	    
kw	color
--	: 
cn	red

"#,
    ),
];
