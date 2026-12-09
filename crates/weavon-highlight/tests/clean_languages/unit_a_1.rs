use super::Case;

pub(super) const CASES: &[Case] = &[
    (
        r#"bash/02-control"#,
        r#"bash"#,
        false,
        r#"if [ -f "$f" ] && [[ $a == b* ]] || (( n > 1 )); then echo y; elif true; then :; else false; fi
for i in 1 2 3; do echo $i; done; while read -r line; do continue; done < file
until false; do break; done; select s in a b; do break; done
case "$x" in a|b) echo ab;; *) echo other;& esac
function f { return 0; }
g() { local x; }
[ -z "$a" -o -n "$b" ] && test -d x
! x; esac; in; }"#,
        r#"cf	if
--	 
bu	[
--	 
ot	-f
--	 
st	"
va	$f
st	"
--	 
bu	]
--	 
kw	&&
--	 
kw	[[
--	 
va	$a
--	 
ot	==
--	 b
pp	*
--	 
kw	]]
--	 
kw	||
--	 
kw	((
--	 
va	n
--	 
op	>
--	 
dv	1
--	 
kw	));
--	 
cf	then
--	 
bu	echo
--	 y
kw	;
--	 
cf	elif
--	 
fu	true
kw	;
--	 
cf	then
--	 
bu	:
kw	;
--	 
cf	else
--	 
fu	false
kw	;
--	 
cf	fi

cf	for
--	 i 
kw	in
--	 1 2 3
kw	;
--	 
cf	do
--	 
bu	echo
--	 
va	$i
kw	;
--	 
cf	done
kw	;
--	 
cf	while
--	 
bu	read
--	 
at	-r
--	 
va	line
kw	;
--	 
cf	do
--	 
cf	continue
kw	;
--	 
cf	done
--	 
op	<
--	 file

cf	until
--	 
fu	false
kw	;
--	 
cf	do
--	 
cf	break
kw	;
--	 
cf	done
kw	;
--	 
cf	select
--	 s 
kw	in
--	 a b
kw	;
--	 
cf	do
--	 
cf	break
kw	;
--	 
cf	done

cf	case
--	 
st	"
va	$x
st	"
--	 
kw	in
--	 
ss	a
kw	|
ss	b
kw	)
--	 
bu	echo
--	 ab
cf	;;
--	 
pp	*
kw	)
--	 
bu	echo
--	 other
cf	;&
--	 
cf	esac

kw	function
fu	 f
--	 
kw	{
--	 
cf	return
--	 
dv	0
kw	;
--	 
kw	}

fu	g()
--	 
kw	{
--	 
bu	local
--	 
va	x
kw	;
--	 
kw	}

bu	[
--	 
ot	-z
--	 
st	"
va	$a
st	"
--	 
ot	-o
--	 
ot	-n
--	 
st	"
va	$b
st	"
--	 
bu	]
--	 
kw	&&
--	 
bu	test
--	 
at	-d
--	 x

ot	! 
ex	x
kw	;
--	 
er	esac
kw	;
--	 
er	in
kw	;
--	 
er	}
"#,
    ),
    (
        r#"bash/03-heredoc-redirect"#,
        r#"bash"#,
        false,
        r#"cat <<EOF
heredoc $x line
EOF
cat <<-'EOT' > out
	literal $x
	EOT
cat << "Q" | wc
q $x
Q
ls -la --color=auto /tmp/*.txt ~/x ./a 2>&1 | grep -v foo >> log &
cmd 2>/dev/null &>all <<< "str" |& tee
a=$((1 + 2 * x)); (( i++ )); let "j = 1"
diff <(sort a) >(cat)
echo {a,b,c} {1..10} file?.txt [abc]*
time sleep 1; coproc foo; exec 3>&1
mycmd --opt=val -x arg; ./script.sh; /usr/bin/env python
sudo apt-get install -y curl && \
  rm -rf /x"#,
        r#"fu	cat
--	 
op	<<EOF

st	heredoc 
va	$x
st	 line

op	EOF

fu	cat
--	 
op	<<-'EOT'
--	 
op	>
--	 out

st	\tliteral $x

op	\tEOT

fu	cat
--	 
op	<< "Q"
--	 
kw	|
--	 
fu	wc

st	q $x

op	Q

fu	ls
--	 
at	-la
--	 
at	--color
op	=
--	auto /tmp/
pp	*
--	.txt ~/x ./a 
dv	2
op	>&
dv	1
--	 
kw	|
--	 
fu	grep
--	 
at	-v
--	 foo 
op	>>
--	 log 
kw	&

ex	cmd
--	 
dv	2
op	>
--	/dev/null 
op	&>
--	all 
op	<<<
--	 
st	"str"
--	 
kw	|&
--	 
fu	tee

va	a
op	=
va	$((
dv	1
--	 
op	+
--	 
dv	2
--	 
op	*
--	 
va	x))
kw	;
--	 
kw	((
--	 
va	i
op	++
--	 
kw	));
--	 
bu	let
--	 
st	"j = 1"

fu	diff
--	 
op	<(
fu	sort
--	 a
op	)
--	 
op	>(
fu	cat
op	)

bu	echo
--	 
dt	{a
op	,
dt	b
op	,
dt	c}
--	 
dt	{
dv	1
dt	..
dv	10
dt	}
--	 file
pp	?
--	.txt 
pp	[
ss	abc
pp	]*

bu	time
--	 sleep 1
kw	;
--	 
bu	coproc
--	 
ex	foo
kw	;
--	 
bu	exec
--	 
dv	3
op	>&
dv	1

ex	mycmd
--	 
at	--opt
op	=
--	val 
at	-x
--	 arg
kw	;
--	 
ex	./script.sh
kw	;
--	 
ex	/usr/bin/env
--	 python

fu	sudo
--	 apt-get install 
at	-y
--	 curl 
kw	&&
--	 
dt	\\

--	  
fu	rm
--	 
at	-rf
--	 /x
"#,
    ),
    (
        r#"bash/05-command-positions"#,
        r#"bash"#,
        false,
        r#"(cd x; foo)
{ ls; foo; }
x | foo; a || foo; b && foo; c & foo
if a; then foo; else foo; fi
for i in x; do foo; done
echo `foo` $(foo) <(foo)"#,
        r#"kw	(
bu	cd
--	 x
kw	;
--	 
ex	foo
kw	)

kw	{
--	 
fu	ls
kw	;
--	 
ex	foo
kw	;
--	 
kw	}

ex	x
--	 
kw	|
--	 
ex	foo
kw	;
--	 
ex	a
--	 
kw	||
--	 
ex	foo
kw	;
--	 
ex	b
--	 
kw	&&
--	 
ex	foo
kw	;
--	 
ex	c
--	 
kw	&
--	 
ex	foo

cf	if
--	 
ex	a
kw	;
--	 
cf	then
--	 
ex	foo
kw	;
--	 
cf	else
--	 
ex	foo
kw	;
--	 
cf	fi

cf	for
--	 i 
kw	in
--	 x
kw	;
--	 
cf	do
--	 
ex	foo
kw	;
--	 
cf	done

bu	echo
--	 
kw	`
ex	foo
kw	`
--	 
va	$(
ex	foo
va	)
--	 
op	<(
ex	foo
op	)
"#,
    ),
    (
        r#"dockerfile/01-bashoneline"#,
        r#"dockerfile"#,
        false,
        r#"RUN echo a; ls -la | grep x && cd /y || exit 1
RUN apt-get update && \
    apt-get install -y curl && \
    rm -rf /var/lib/apt/lists/*
RUN --mount=type=cache,target=/x make build
RUN ["executable", "param1"]
RUN if [ -f x ]; then echo "$HOME"; fi
RUN x=1 && echo ${x:-2} $(date) `pwd` 'q'
RUN for i in 1 2; do echo $i; done
CMD echo $A
ENTRYPOINT exec /usr/bin/app --flag"#,
        r#"kw	RUN
--	 
bu	echo
--	 a
kw	;
--	 
fu	ls
--	 
at	-la
--	 
kw	|
--	 
fu	grep
--	 x 
kw	&&
--	 
bu	cd
--	 /y 
kw	||
--	 
bu	exit
--	 1

kw	RUN
--	 
ex	apt-get
--	 update 
kw	&&
--	 
dt	\\

--	    
ex	apt-get
--	 install 
at	-y
--	 curl 
kw	&&
--	 
dt	\\

--	    
fu	rm
--	 
at	-rf
--	 /var/lib/apt/lists/
pp	*

kw	RUN
--	 
op	--mount=type=cache,target=/x
--	 
fu	make
--	 build

kw	RUN
--	 [
st	"executable"
--	, 
st	"param1"
--	]

kw	RUN
--	 
cf	if
--	 
bu	[
--	 
ot	-f
--	 x 
bu	]
kw	;
--	 
cf	then
--	 
bu	echo
--	 
st	"
va	$HOME
st	"
kw	;
--	 
cf	fi

kw	RUN
--	 
va	x
op	=
--	1 
kw	&&
--	 
bu	echo
--	 
va	${x
op	:-
--	2
va	}
--	 
va	$(
fu	date
va	)
--	 
kw	`
bu	pwd
kw	`
--	 
st	'q'

kw	RUN
--	 
cf	for
--	 i 
kw	in
--	 1 2
kw	;
--	 
cf	do
--	 
bu	echo
--	 
va	$i
kw	;
--	 
cf	done

kw	CMD
--	 
bu	echo
--	 
va	$A

kw	ENTRYPOINT
--	 
bu	exec
--	 /usr/bin/app 
at	--flag
"#,
    ),
    (
        r#"elixir/02-control-ops"#,
        r#"elixir"#,
        false,
        r#"case x do
  {:ok, v} -> v
  _ -> raise "err"
end
cond do x > 1 -> 1; true -> 2 end
with {:ok, a} <- f(), do: a
fn x -> x + 1 end; &Enum.count/1; &(&1 + &2)
try do: throw(1), rescue: e in RuntimeError -> e, catch: x -> x, after: :ok
receive do msg -> msg after 100 -> :timeout end
a = 1; b == c; d != e; f === g; h =~ i; j && k || l; not m; n and o or p; q <> r; s ++ t; u -- v; w in x
x |> y; a <|> b; a ~> b; a .. b; a..b//2; a ** b; a :: b; a -> b; a <- b; a \\ b; ^pin; a = b
x.(1); IO.puts("a"); Kernel.+(1, 2); unless a, do: b; for x <- l, into: %{}, do: x; reraise e, s"#,
        r#"kw	case
--	 x 
kw	do

--	  {
va	:ok
--	, v} 
er	->
--	 v

--	  
co	_
--	 
er	->
--	 
cf	raise
--	 
st	"err"

kw	end

cf	cond
--	 
kw	do
--	 x 
er	>
--	 
dv	1
--	 
er	->
--	 
dv	1
--	; 
va	true
--	 
er	->
--	 
dv	2
--	 
kw	end

kw	with
--	 {
va	:ok
--	, a} 
er	<-
--	 
fu	f
--	(), 
va	do:
--	 a

kw	fn
--	 x 
er	->
--	 x 
er	+
--	 
dv	1
--	 
kw	end
--	; 
er	&
--	Enum.count
er	/
dv	1
--	; 
er	&
--	(
er	&
dv	1
--	 
er	+
--	 
er	&
dv	2
--	)

cf	try
--	 
va	do:
--	 
cf	throw
--	(
dv	1
--	), 
va	rescue:
--	 e 
kw	in
--	 RuntimeError 
er	->
--	 e, 
va	catch:
--	 x 
er	->
--	 x, 
va	after:
--	 
va	:ok

kw	receive
--	 
kw	do
--	 msg 
er	->
--	 msg 
kw	after
--	 
dv	100
--	 
er	->
--	 
va	:timeout
--	 
kw	end

--	a 
er	=
--	 
dv	1
--	; b 
er	==
--	 c; d 
er	!=
--	 e; f 
er	===
--	 g; h 
er	=~
--	 i; j 
er	&&
--	 k 
er	||
--	 l; 
kw	not
--	 m; n 
kw	and
--	 o 
kw	or
--	 p; q 
er	<>
--	 r; s 
er	++
--	 t; u 
er	--
--	 v; w 
kw	in
--	 x

--	x 
er	|>
--	 y; a 
er	<|>
--	 b; a 
er	~>
--	 b; a 
op	..
--	 b; a
op	..
--	b
er	//
dv	2
--	; a 
er	**
--	 b; a 
op	::
--	 b; a 
er	->
--	 b; a 
er	<-
--	 b; a 
er	\\\\
--	 b; 
er	^
--	pin; a 
er	=
--	 b

--	x.(
dv	1
--	); IO.
fu	puts
--	(
st	"a"
--	); Kernel.
er	+
--	(
dv	1
--	, 
dv	2
--	); 
cf	unless
--	 a, 
va	do:
--	 b; 
kw	for
--	 x 
er	<-
--	 l, 
va	into:
--	 %{}, 
va	do:
--	 x; 
cf	reraise
--	 e, s
"#,
    ),
    (
        r#"elixireex/01-expression"#,
        r#"elixireex"#,
        false,
        r#"<%= @doc %> <%= @moduledoc "x" %> <%= @items |> length() %> <%= _x %> <%= :a %>
<%= if @user do %>Hi <%= @user.name %><% else %>Guest<% end %>
<%= for item <- @items do %><li><%= item.name %></li><% end %>
<%= "a #{b}" <> ~s(c) %> <%# comment %> <%% raw %>"#,
        r#"bu	<%=
--	 
fu	@doc
--	 
bu	%>
--	 
bu	<%=
--	 
fu	@moduledoc
--	 
st	"x"
--	 
bu	%>
--	 
bu	<%=
--	 
fu	@items
--	 
er	|>
--	 
fu	length
--	() 
bu	%>
--	 
bu	<%=
--	 
co	_x
--	 
bu	%>
--	 
bu	<%=
--	 
va	:a
--	 
bu	%>

bu	<%=
--	 
cf	if
--	 
fu	@user
--	 
kw	do
--	 
bu	%>
--	Hi 
bu	<%=
--	 
fu	@user
--	.name 
bu	%><%
--	 
cf	else
--	 
bu	%>
--	Guest
bu	<%
--	 
kw	end
--	 
bu	%>

bu	<%=
--	 
kw	for
--	 item 
er	<-
--	 
fu	@items
--	 
kw	do
--	 
bu	%>
--	<li>
bu	<%=
--	 item.name 
bu	%>
--	</li>
bu	<%
--	 
kw	end
--	 
bu	%>

bu	<%=
--	 
st	"a 
fu	#{
--	b
fu	}
st	"
--	 
er	<>
--	 
st	~s(c)
--	 
bu	%>
--	 
bu	<%
co	# comment %> <%% raw %>
"#,
    ),
    (
        r#"elixirheex/04-entityrefs-attr"#,
        r#"elixirheex"#,
        false,
        r#"<p a="x &amp; & y &#1; &bogus" b='q &lt;'>t &amp;</p>"#,
        r#"bu	<
kw	p
--	 a
op	=
st	"x 
dv	&amp;
st	 
er	&
st	 y 
dv	&#1;
st	 
er	&
st	bogus"
--	 b
op	=
st	'q &lt;'>t &amp;</p>
"#,
    ),
    (
        r#"html/02-tags-attrs"#,
        r#"html"#,
        false,
        r#"<foo> <my-el x=1> <svg:rect/> <DIV CLASS="a"> <Div> <a.b> <a_b> <a1> <_x> <1x> <:x> <a->
</p > < p> </ p> </> <> </p x> <p
  class="a"
  id=b>x</p>
<p class = "a" title= 'b' data-a=c/d>
<p "x"> <p x"y"> <p a<b> <p a&amp;b> <p ="x"> <p x=> <p x= > <p / >
<img src=a.png alt=x/> <p data-x="1"data-y="2"> <p x="a>b"> <p x='a"b'>
<p title="a
b">z</p>
<p	class="t">tab</p> <input type="checkbox" checked> <br />
a > b < c"#,
        r#"dt	<
kw	foo
dt	>
--	 
dt	<
kw	my-el
ot	 x
op	=
st	1
dt	>
--	 
dt	<
kw	svg
ot	:rect
dt	/>
--	 
dt	<
kw	DIV
ot	 CLASS
op	=
st	"a"
dt	>
--	 
dt	<
kw	Div
dt	>
--	 
dt	<
kw	a.b
dt	>
--	 
dt	<
kw	a_b
dt	>
--	 
dt	<
kw	a1
dt	>
--	 
dt	<
kw	_x
dt	>
--	 
er	<
--	1x> 
dt	<
kw	:x
dt	>
--	 
dt	<
kw	a-
dt	>

dt	</
kw	p
--	 
dt	>
--	 
er	<
--	 p> 
er	<
--	/ p> 
er	<
--	/> 
er	<
--	> 
dt	</
kw	p
--	 
er	x
dt	>
--	 
dt	<
kw	p

ot	  class
op	=
st	"a"

ot	  id
op	=
st	b
dt	>
--	x
dt	</
kw	p
dt	>

dt	<
kw	p
ot	 class 
op	=
--	 
st	"a"
ot	 title
op	=
--	 
st	'b'
ot	 data-a
op	=
st	c/d
dt	>

dt	<
kw	p
ot	 
er	"
ot	x
er	"
dt	>
--	 
dt	<
kw	p
ot	 x
er	"
ot	y
er	"
dt	>
--	 
dt	<
kw	p
ot	 a
er	<
ot	b
dt	>
--	 
dt	<
kw	p
ot	 a
er	&
ot	amp
er	;
ot	b
dt	>
--	 
dt	<
kw	p
ot	 
op	=
st	"x"
dt	>
--	 
dt	<
kw	p
ot	 x
op	=
dt	>
--	 
dt	<
kw	p
ot	 x
op	=
--	 
dt	>
--	 
dt	<
kw	p
ot	 
er	/
ot	 
dt	>

dt	<
kw	img
ot	 src
op	=
st	a.png
ot	 alt
op	=
st	x/
dt	>
--	 
dt	<
kw	p
ot	 data-x
op	=
st	"1"
ot	data-y
op	=
st	"2"
dt	>
--	 
dt	<
kw	p
ot	 x
op	=
st	"a>b"
dt	>
--	 
dt	<
kw	p
ot	 x
op	=
st	'a"b'
dt	>

dt	<
kw	p
ot	 title
op	=
st	"a

st	b"
dt	>
--	z
dt	</
kw	p
dt	>

dt	<
kw	p
ot	\tclass
op	=
st	"t"
dt	>
--	tab
dt	</
kw	p
dt	>
--	 
dt	<
kw	input
ot	 type
op	=
st	"checkbox"
ot	 checked
dt	>
--	 
dt	<
kw	br
ot	 
dt	/>

--	a > b 
er	<
--	 c
"#,
    ),
    (
        r#"html/03-entities"#,
        r#"html"#,
        false,
        r#"&amp; &#169; &#x41; &#X41; &nbsp &bogus; &AMP; &amp &lt;b&gt; &a1; &a1b;
&amp
&amp.x &amp&amp; &1; &A; &a; &x-y; &x.y; &x_y; &; & x
&#0; &#x; &#xa; &#xg; &#169 &#x41 &#12a; &#;
<a href="x?a=1&amp;b=2&c">y</a>"#,
        r#"dv	&amp;
--	 
dv	&#169;
--	 
dv	&#x41;
--	 
dv	&#X41;
--	 
dv	&nbsp
--	 
dv	&bogus;
--	 
dv	&AMP;
--	 
dv	&amp
--	 
dv	&lt;
--	b
dv	&gt;
--	 
dv	&a1;
--	 
dv	&a1b;

dv	&amp

dv	&amp
--	.x 
dv	&amp&amp;
--	 
er	&
--	1; 
er	&
--	A; 
er	&
--	a; 
er	&
--	x-y; 
er	&
--	x.y; 
er	&
--	x_y; 
er	&
--	; 
er	&
--	 x

dv	&#0;
--	 
er	&
--	#x; 
dv	&#xa;
--	 
er	&
--	#xg; 
er	&
--	#169 
er	&
--	#x41 
er	&
--	#12a; 
er	&
--	#;

dt	<
kw	a
ot	 href
op	=
st	"x?a=1
dv	&amp;
st	b=2
er	&
st	c"
dt	>
--	y
dt	</
kw	a
dt	>
"#,
    ),
    (
        r#"html/05-script"#,
        r#"html"#,
        false,
        r#"<script src="a.js" async></script>
<script>var s = "</script>"; x</script>
<script>
// </script> after
</script>
<SCRIPT>var a;</SCRIPT>
<script type="module">import x from "y";</script>
<script>/* a </script> b */</script>
<script type="application/json">{"a": 1}</script>
<script type = "a">y</script>
<script typex="a">y</script>
<script data-type="a">y</script>
<script type="text/html">var x = 1; <b>&amp;</b></script>
<script type='text/html'>var x = 1; <b>&amp;</b></script>
<script type=text/html>var x = 1;</script>
<script type="text/x-handlebars-template">var x = 1; <b>&amp;</b></script>
<script type="text/template">var x = 1; <b>&amp;</b></script>
<script>
if (a < b) { }
</script >
<script>x</script
>
<script>var a = `
</script>`;</script>
<script>
/* multi
line </script> */
</script>"#,
        r#"dt	<
kw	script
ot	 src
op	=
st	"a.js"
ot	 async
dt	></
kw	script
dt	>

dt	<
kw	script
dt	>
kw	var
--	 s 
op	=
--	 
st	"</script>"
op	;
--	 x
dt	</
kw	script
dt	>

dt	<
kw	script
dt	>

co	// 
dt	</
kw	script
dt	>
--	 after

dt	</
kw	script
dt	>

dt	<
kw	SCRIPT
dt	>
kw	var
--	 a
op	;
dt	</
kw	SCRIPT
dt	>

dt	<
kw	script
ot	 type=
st	"module"
dt	>
im	import
--	 x 
im	from
--	 
st	"y"
op	;
dt	</
kw	script
dt	>

dt	<
kw	script
dt	>
co	/* a </script> b */
dt	</
kw	script
dt	>

dt	<
kw	script
ot	 type=
st	"application/json"
dt	>
--	{
st	"a"
op	:
--	 
dv	1
--	}
dt	</
kw	script
dt	>

dt	<
kw	script
ot	 type
--	 
ot	=
--	 
st	"a"
dt	>
--	y
dt	</
kw	script
dt	>

dt	<
kw	script
ot	 typex
op	=
st	"a"
dt	>
--	y
dt	</
kw	script
dt	>

dt	<
kw	script
ot	 data-type
op	=
st	"a"
dt	>
--	y
dt	</
kw	script
dt	>

dt	<
kw	script
ot	 type=
st	"text/html"
dt	>
--	var x = 1; 
dt	<
kw	b
dt	>
dv	&amp;
dt	</
kw	b
dt	></
kw	script
dt	>

dt	<
kw	script
ot	 type=
st	'text/html'
dt	>
--	var x = 1; 
dt	<
kw	b
dt	>
dv	&amp;
dt	</
kw	b
dt	></
kw	script
dt	>

dt	<
kw	script
ot	 type=
st	text/html
dt	>
kw	var
--	 x 
op	=
--	 
dv	1
op	;
dt	</
kw	script
dt	>

dt	<
kw	script
ot	 type=
st	"text/x-handlebars-template"
dt	>
--	var x = 1; 
kw	<b>
dv	&amp;
kw	</b>
dt	</
kw	script
dt	>

dt	<
kw	script
ot	 type=
st	"text/template"
dt	>
kw	var
--	 x 
op	=
--	 
dv	1
op	;
--	 
op	<
--	b
op	>&
--	amp
op	;</
--	b
op	>
dt	</
kw	script
dt	>

dt	<
kw	script
dt	>

cf	if
--	 (a 
op	<
--	 b) { }

dt	</
kw	script
--	 
dt	>

dt	<
kw	script
dt	>
--	x
dt	</
kw	script

dt	>

dt	<
kw	script
dt	>
kw	var
--	 a 
op	=
--	 
vs	`

vs	</script>`
op	;
dt	</
kw	script
dt	>

dt	<
kw	script
dt	>

co	/* multi

co	line </script> */

dt	</
kw	script
dt	>
"#,
    ),
    (
        r#"html/06-style-rcdata"#,
        r#"html"#,
        false,
        r#"<style media="screen and (max-width: 10px)">a { color: red }</style>
<style>p::before { content: "</style>"; }</style>
<STYLE>p{}</STYLE>
<style lang="scss">$a: 1;</style>
<style type="text/css" media=all>a{}</style>
<style>
.x #y { margin: 0 auto !important; }
@media screen { a { b: c } }
</style>
<textarea>&amp; & <b>x</b></textarea>
<title>a <b> c &amp;</title>
<pre><b>x</b> &amp;</pre>"#,
        r#"dt	<
kw	style
ot	 media
op	=
st	"screen and (max-width: 10px)"
dt	>
--	a { 
kw	color
ch	:
--	 
cn	red
--	 }
dt	</
kw	style
dt	>

dt	<
kw	style
dt	>
--	p
in	::before
--	 { 
kw	content
ch	:
--	 
st	"</style>"
op	;
--	 }
dt	</
kw	style
dt	>

dt	<
kw	STYLE
dt	>
--	p{}
dt	</
kw	STYLE
dt	>

dt	<
kw	style
ot	 lang
op	=
st	"scss"
dt	>
--	$a
in	:
--	 1;
dt	</
kw	style
dt	>

dt	<
kw	style
ot	 type
op	=
st	"text/css"
ot	 media
op	=
st	all
dt	>
--	a{}
dt	</
kw	style
dt	>

dt	<
kw	style
dt	>

fu	.x
--	 
pp	#y
--	 { 
kw	margin
ch	:
--	 
dv	0
--	 
bu	auto
--	 
at	!important
op	;
--	 }

im	@media
--	 
an	screen
--	 { a { b
ch	:
--	 
dv	c 
--	} }

dt	</
kw	style
dt	>

dt	<
kw	textarea
dt	>
dv	&amp;
--	 
er	&
--	 <b>x</b>
dt	</
kw	textarea
dt	>

dt	<
kw	title
dt	>
--	a <b> c 
dv	&amp;
dt	</
kw	title
dt	>

dt	<
kw	pre
dt	><
kw	b
dt	>
--	x
dt	</
kw	b
dt	>
--	 
dv	&amp;
dt	</
kw	pre
dt	>
"#,
    ),
    (
        r#"html/07-upstream-5627"#,
        r#"html"#,
        false,
        r#"--><!--<script>alert('Escaped!')</script>"#,
        r#"--	-->
co	<!--<script>alert('Escaped!')</script>
"#,
    ),
    (
        r#"html/08-upstream-5627b"#,
        r#"html"#,
        false,
        r#"Something"#,
        r#"--	Something
"#,
    ),
    (
        r#"ini/01-document"#,
        r#"ini"#,
        false,
        r#"; comment
# hash comment
[section]
key = value
num=1
flt = 1.5
b = true
c = off
quoted = "str"
spaced key = v w
[sec.sub]
k:v
 indented = x
novalue
key = value ; trailing
key2 = value # trailing
[bad"#,
        r#"co	; comment

co	# hash comment

kw	[section]

dt	key 
ot	=
st	 value

dt	num
ot	=
dv	1

dt	flt 
ot	=
st	 
fl	1.5

dt	b 
ot	=
st	 
kw	true

dt	c 
ot	=
st	 
kw	off

dt	quoted 
ot	=
st	 "str"

dt	spaced key 
ot	=
st	 v w

kw	[sec.sub]

dt	k:v

dt	 indented 
ot	=
st	 x

dt	novalue

dt	key 
ot	=
st	 value ; trailing

dt	key2 
ot	=
st	 value # trailing

dt	[bad
"#,
    ),
];
