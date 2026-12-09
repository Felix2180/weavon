use super::Case;

pub(super) const CASES: &[Case] = &[
    (
        r#"kotlin/w10-probe"#,
        r#"kotlin"#,
        false,
        r#"// line comment TODO
/* block */
/** KDoc @param x */
package com.example.app
import kotlin.math.*
@file:JvmName("X")
@Suppress("UNUSED") data class User(val name: String, var age: Int = 0) : Base(), Comparable<User>
sealed interface Shape
enum class Color { RED, GREEN }
object Singleton { const val MAX = 0x1F + 0b101 + 1_000L + 1.5e3 + 2.5f + 10u }
fun <T> List<T>.second(): T? = this.getOrNull(1)
suspend fun main(args: Array<String>) {
    val s = "interp $name ${user.age} \n \u0041"
    val raw = """raw $x
    multi"""
    val c = 'c'; val u = '\u0041'
    var n: Int? = null
    if (n is Int && n !in 0..10) return
    when (n) { 1 -> println("one"); else -> throw IllegalStateException() }
    for (i in 0 until 10 step 2) continue
    val l = listOf(1, 2).map { it * 2 }.filter { x -> x > 1 }
    try { n!!.toString() } catch (e: Exception) { } finally { }
    val b: Boolean = true && !false || n == null
    lateinit var v: String; override fun toString() = super.toString()
}"#,
        r#"co	// line comment 
al	TODO

co	/* block */

co	/** KDoc @param x */

kw	package
--	 
im	com
op	.
im	example
op	.
im	app

kw	import
--	 
im	kotlin
op	.
im	math
op	.*

at	@file
op	:
at	JvmName
op	(
st	"X"
op	)

at	@Suppress
op	(
st	"UNUSED"
op	)
--	 
kw	data
--	 
kw	class
--	 User
op	(
kw	val
--	 
va	name
op	:
--	 
dt	String
op	,
--	 
kw	var
--	 
va	age
op	:
--	 
dt	Int
--	 
op	=
--	 
dv	0
op	)
--	 
op	:
--	 
dt	Base
op	(),
--	 
dt	Comparable
op	<
dt	User
op	>

kw	sealed
--	 
kw	interface
--	 Shape

kw	enum
--	 
kw	class
--	 Color 
op	{
--	 RED
op	,
--	 GREEN 
op	}

kw	object
--	 Singleton 
op	{
--	 
kw	const
--	 
kw	val
--	 
va	MAX
--	 
op	=
--	 
bn	0x1F
--	 
op	+
--	 
bn	0b101
--	 
op	+
--	 
dv	1_000L
--	 
op	+
--	 
fl	1.5e3
--	 
op	+
--	 
fl	2.5f
--	 
op	+
--	 
dv	10u
--	 
op	}

kw	fun
--	 
op	<
dt	T
op	>
--	 
fu	List
op	<
dt	T
op	>.
fu	second
op	():
--	 
dt	T
op	?
--	 
op	=
--	 
kw	this
op	.
--	getOrNull
op	(
dv	1
op	)

--	suspend 
kw	fun
--	 
fu	main
op	(
va	args
op	:
--	 
dt	Array
--	<
va	String
--	>
op	)
--	 
op	{

--	    
kw	val
--	 
va	s
--	 
op	=
--	 
st	"interp 
ss	$name
st	 
ss	${
--	user
op	.
--	age
ss	}
st	 
sc	\\n
st	 
sc	\\u0041
st	"

--	    
kw	val
--	 
va	raw
--	 
op	=
--	 
st	"""raw 
ss	$x

st	    multi"""

--	    
kw	val
--	 
va	c
--	 
op	=
--	 
ch	'c'
op	;
--	 
kw	val
--	 
va	u
--	 
op	=
--	 
ch	'\\u0041'

--	    
kw	var
--	 
va	n
op	:
--	 
kw	Int
op	?
--	 
op	=
--	 
kw	null

--	    
cf	if
--	 
op	(
--	n 
kw	is
--	 
kw	Int
--	 
op	&&
--	 n 
op	!
kw	in
--	 
fl	0..10
op	)
--	 
kw	return

--	    
cf	when
--	 
op	(
--	n
op	)
--	 
op	{
--	 
dv	1
--	 
op	->
--	 println
op	(
st	"one"
op	);
--	 
cf	else
--	 
op	->
--	 
kw	throw
--	 IllegalStateException
op	()
--	 
op	}

--	    
cf	for
--	 
op	(
--	i 
kw	in
--	 
dv	0
--	 until 
dv	10
--	 step 
dv	2
op	)
--	 
cf	continue

--	    
kw	val
--	 
va	l
--	 
op	=
--	 listOf
op	(
dv	1
op	,
--	 
dv	2
op	).
--	map 
op	{
--	 it 
op	*
--	 
dv	2
--	 
op	}.
--	filter 
op	{
--	 x 
op	->
--	 x 
op	>
--	 
dv	1
--	 
op	}

--	    
cf	try
--	 
op	{
--	 n
op	!!.
--	toString
op	()
--	 
op	}
--	 
cf	catch
--	 
op	(
--	e
op	:
--	 Exception
op	)
--	 
op	{
--	 
op	}
--	 
cf	finally
--	 
op	{
--	 
op	}

--	    
kw	val
--	 
va	b
op	:
--	 
kw	Boolean
--	 
op	=
--	 
kw	true
--	 
op	&&
--	 
op	!
kw	false
--	 
op	||
--	 n 
op	==
--	 
kw	null

--	    
kw	lateinit
--	 
kw	var
--	 
va	v
op	:
--	 
kw	String
op	;
--	 
kw	override
--	 
kw	fun
--	 
fu	toString
op	()
--	 
op	=
--	 
kw	super
op	.
--	toString
op	()

op	}

"#,
    ),
    (
        r#"scala/w10-probe"#,
        r#"scala"#,
        false,
        r#"// line comment TODO
/* block /* nested */ */
/** Scaladoc @param x */
package com.example
import scala.collection.mutable.{Map => MMap, _}
@deprecated("x", "1.0")
sealed trait Shape
case class Circle(r: Double) extends Shape with Serializable
object Main extends App {
  val n = 0x1F + 1_000L + 1.5e3 + 2.5f + 'c'.toInt
  var s: String = s"interp $n ${n + 1}\n" + f"$n%2d" + raw"raw\n" + """multi
  line"""
  lazy val sym = 'symbol
  def area(sh: Shape): Double = sh match {
    case Circle(r) if r > 0 => math.Pi * r * r
    case _ => throw new IllegalArgumentException("e")
  }
  implicit def conv(x: Int): String = x.toString
  for (i <- 1 to 10 if i % 2 == 0) yield i
  while (true) { return }
  val b: Boolean = true && !false || null == None
  given Ordering[Int] = Ordering.Int
  extension (x: Int) def sq = x * x
  try println(Some(1).getOrElse(0)) catch { case e: Exception => } finally {}
}"#,
        r#"co	// line comment 
al	TODO

co	/* block /* nested */
--	 
op	*/

co	/**
--	 Scaladoc
co	 
an	@param
co	 
an	x
co	 */

kw	package
--	 com
op	.
--	example

kw	import
--	 scala
op	.
--	collection
op	.
--	mutable
op	.{
ex	Map
--	 
op	=>
--	 MMap
op	,
--	 _
op	}

--	@
fu	deprecated
op	(
st	"x"
op	,
--	 
st	"1.0"
op	)

kw	sealed
--	 
kw	trait
--	 
ex	Shape

cf	case
--	 
kw	class
--	 
fu	Circle
op	(
--	r
op	:
--	 
ex	Double
op	)
--	 
kw	extends
--	 
ex	Shape
--	 
kw	with
--	 
ex	Serializable

kw	object
--	 Main 
kw	extends
--	 App 
op	{

--	  
kw	val
--	 n 
op	=
--	 
bn	0x1F
--	 
op	+
--	 
dv	1
--	_000L 
op	+
--	 
fl	1.5e3
--	 
op	+
--	 
fl	2.5f
--	 
op	+
--	 
ch	'c'
op	.
--	toInt

--	  
kw	var
--	 s
op	:
--	 
ex	String
--	 
op	=
--	 
ss	s"
st	interp 
ss	$n
st	 
ss	${
--	n 
op	+
--	 
dv	1
ss	}
ch	\\n
ss	"
--	 
op	+
--	 
ss	f"$n%2d"
--	 
op	+
--	 
vs	raw"
st	raw\\n
vs	"
--	 
op	+
--	 
st	"""multi

st	  line"""

--	  
kw	lazy
--	 
kw	val
--	 sym 
op	=
--	 
er	'
--	symbol

--	  
kw	def
--	 
fu	area
op	(
--	sh
op	:
--	 
ex	Shape
op	):
--	 
ex	Double
--	 
op	=
--	 sh 
cf	match
--	 
op	{

--	    
cf	case
--	 
fu	Circle
op	(
--	r
op	)
--	 
cf	if
--	 r 
op	>
--	 
dv	0
--	 
op	=>
--	 math
op	.
--	Pi 
op	*
--	 r 
op	*
--	 r

--	    
cf	case
--	 _ 
op	=>
--	 
cf	throw
--	 
kw	new
--	 
ex	IllegalArgumentException
op	(
st	"e"
op	)

--	  
op	}

--	  
kw	implicit
--	 
kw	def
--	 
fu	conv
op	(
--	x
op	:
--	 
bu	Int
op	):
--	 
ex	String
--	 
op	=
--	 x
op	.
--	toString

--	  
cf	for
--	 
op	(
--	i 
op	<-
--	 
dv	1
--	 to 
dv	10
--	 
cf	if
--	 i 
op	%
--	 
dv	2
--	 
op	==
--	 
dv	0
op	)
--	 
cf	yield
--	 i

--	  
cf	while
--	 
op	(
kw	true
op	)
--	 
op	{
--	 
cf	return
--	 
op	}

--	  
kw	val
--	 b
op	:
--	 
ex	Boolean
--	 
op	=
--	 
kw	true
--	 
op	&&
--	 
op	!
kw	false
--	 
op	||
--	 
kw	null
--	 
op	==
--	 
bu	None

--	  given Ordering
op	[
bu	Int
op	]
--	 
op	=
--	 Ordering
op	.
bu	Int

--	  
fu	extension
--	 
op	(
--	x
op	:
--	 
bu	Int
op	)
--	 
kw	def
--	 sq 
op	=
--	 x 
op	*
--	 x

--	  
cf	try
--	 
fu	println
op	(
bu	Some
op	(
dv	1
op	).
fu	getOrElse
op	(
dv	0
op	))
--	 
cf	catch
--	 
op	{
--	 
cf	case
--	 e
op	:
--	 
ex	Exception
--	 
op	=>
--	 
op	}
--	 
cf	finally
--	 
op	{}

op	}

"#,
    ),
    (
        r#"groovy/w10-probe"#,
        r#"groovy"#,
        false,
        r#"// line comment TODO
/* block */
/** Groovydoc */
#!/usr/bin/env groovy
package com.example
import groovy.transform.CompileStatic
@CompileStatic
class Greeter implements Runnable {
    def name = 'single'
    String s = "interp ${name} $name \n"
    def t = """triple $name""" + '''raw'''
    def re = /slashy \d+/
    def dollar = $/dollar slashy/$
    int n = 0x1F + 1_000 + 1.5e3 + 10G + 2.5d
    void run() {
        def list = [1, 2, 3].collect { it * 2 }
        def map = [a: 1, b: 2]
        if (name in list && !false) println "yes"
        list.each { x -> assert x > 0 }
        switch (n) { case 1..10: break; default: return }
        try { throw new Exception("e") } catch (e) {} finally {}
        def b = true ?: null; def c = obj?.prop; def d = list*.size()
    }
}
dependencies { implementation 'org.x:y:1.0' }"#,
        r#"co	// line comment 
al	TODO

co	/* block */

co	/**
--	 Groovydoc 
co	*/

--	#
op	!
st	/usr/
--	bin
op	/
--	env groovy

kw	package
--	 com
op	.
--	example

kw	import
--	 groovy
op	.
--	transform
op	.
--	CompileStatic

--	@CompileStatic

kw	class
--	 Greeter 
kw	implements
--	 
bu	Runnable
--	 
op	{

--	    
dt	def
--	 name 
op	=
--	 
st	'single'

--	    
bu	String
--	 s 
op	=
--	 
st	"interp 
ss	${
--	name
ss	}
st	 
ss	$name
st	 
sc	\\n
st	"

--	    
dt	def
--	 t 
op	=
--	 
st	"""triple 
ss	$name
st	"""
--	 
op	+
--	 
st	'''raw'''

--	    
dt	def
--	 re 
op	=
--	 
st	/slashy 
er	\\d
st	+/

--	    
dt	def
--	 dollar 
op	=
--	 
st	$/dollar slashy/$

--	    
dt	int
--	 n 
op	=
--	 
bn	0x1F
--	 
op	+
--	 
dv	1_000
--	 
op	+
--	 
fl	1.5e3
--	 
op	+
--	 
fl	10G
--	 
op	+
--	 
fl	2.5d

--	    
dt	void
--	 
fu	run
op	()
--	 
op	{

--	        
dt	def
--	 list 
op	=
--	 
op	[
dv	1
op	,
--	 
dv	2
op	,
--	 
dv	3
op	].
fu	collect
--	 
op	{
--	 it 
op	*
--	 
dv	2
--	 
op	}

--	        
dt	def
--	 map 
op	=
--	 
op	[
--	a
op	:
--	 
dv	1
op	,
--	 b
op	:
--	 
dv	2
op	]

--	        
cf	if
--	 
op	(
--	name 
kw	in
--	 list 
op	&&
--	 
op	!
kw	false
op	)
--	 println 
st	"yes"

--	        list
op	.
fu	each
--	 
op	{
--	 x 
op	->
--	 
kw	assert
--	 x 
op	>
--	 
dv	0
--	 
op	}

--	        
cf	switch
--	 
op	(
--	n
op	)
--	 
op	{
--	 
cf	case
--	 
fl	1..10
op	:
--	 
cf	break
op	;
--	 
kw	default
op	:
--	 
cf	return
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
bu	Exception
op	(
st	"e"
op	)
--	 
op	}
--	 
cf	catch
--	 
op	(
--	e
op	)
--	 
op	{}
--	 
cf	finally
--	 
op	{}

--	        
dt	def
--	 b 
op	=
--	 
kw	true
--	 
op	?:
--	 
kw	null
op	;
--	 
dt	def
--	 c 
op	=
--	 obj
op	?.
--	prop
op	;
--	 
dt	def
--	 d 
op	=
--	 list
op	*.
fu	size
op	()

--	    
op	}

op	}

--	dependencies 
op	{
--	 implementation 
st	'org.x:y:1.0'
--	 
op	}

"#,
    ),
    (
        r#"objectivec/w10-probe"#,
        r#"objectivec"#,
        false,
        r#"// line comment TODO
/* block */
#import <Foundation/Foundation.h>
#include "local.h"
#define MAX 10
@interface Person : NSObject <NSCopying>
@property (nonatomic, strong) NSString *name;
- (instancetype)initWithName:(NSString *)name;
+ (void)classMethod;
@end
@implementation Person
@synthesize name = _name;
- (instancetype)initWithName:(NSString *)name {
    self = [super init];
    if (self != nil) { _name = [name copy]; }
    NSLog(@"Hello %@ %d\n", name, 0x1F + 1.5e3f + 10UL);
    NSArray *a = @[@1, @"two", @YES]; NSDictionary *d = @{@"k": @(2)};
    id obj = nil; BOOL b = YES && NO; SEL s = @selector(foo:); char c = 'c';
    @try { @throw [NSException exceptionWithName:@"e" reason:nil userInfo:nil]; } @catch (NSException *e) {} @finally {}
    for (id x in a) { break; }
    dispatch_async(dispatch_get_main_queue(), ^{ return; });
    return self;
}
@end"#,
        r#"co	// line comment 
al	TODO

co	/* block */

pp	#import 
im	<Foundation/Foundation.h>

pp	#include 
im	"local.h"

pp	#define MAX 10

kw	@interface
--	 Person 
op	:
--	 NSObject 
op	<
--	NSCopying
op	>

--	@property 
op	(
--	nonatomic
op	,
--	 strong
op	)
--	 NSString 
op	*
--	name
op	;

op	-
--	 
op	(
--	instancetype
op	)
--	initWithName
op	:(
--	NSString 
op	*)
--	name
op	;

op	+
--	 
op	(
dt	void
op	)
--	classMethod
op	;

kw	@end

kw	@implementation
--	 Person

--	@synthesize name 
op	=
--	 _name
op	;

op	-
--	 
op	(
--	instancetype
op	)
--	initWithName
op	:(
--	NSString 
op	*)
--	name 
op	{

--	    
kw	self
--	 
op	=
--	 
op	[
kw	super
--	 init
op	];

--	    
kw	if
--	 
op	(
kw	self
--	 
op	!=
--	 nil
op	)
--	 
op	{
--	 _name 
op	=
--	 
op	[
--	name copy
op	];
--	 
op	}

--	    NSLog
op	(
st	@"Hello %@ %d
sc	\\n
st	"
op	,
--	 name
op	,
--	 
bn	0x1F
--	 
op	+
--	 
fl	1.5e3f
--	 
op	+
--	 
dv	10UL
op	);

--	    NSArray 
op	*
--	a 
op	=
--	 @
op	[
--	@1
op	,
--	 
st	@"two"
op	,
--	 @YES
op	];
--	 NSDictionary 
op	*
--	d 
op	=
--	 @
op	{
st	@"k"
op	:
--	 @
op	(
dv	2
op	)};

--	    id obj 
op	=
--	 nil
op	;
--	 BOOL b 
op	=
--	 YES 
op	&&
--	 NO
op	;
--	 SEL s 
op	=
--	 
kw	@selector
op	(
--	foo
op	:);
--	 
dt	char
--	 c 
op	=
--	 
ch	'c'
op	;

--	    @try 
op	{
--	 @throw 
op	[
--	NSException exceptionWithName
op	:
st	@"e"
--	 reason
op	:
--	nil userInfo
op	:
--	nil
op	];
--	 
op	}
--	 @catch 
op	(
--	NSException 
op	*
--	e
op	)
--	 
op	{}
--	 @finally 
op	{}

--	    
kw	for
--	 
op	(
--	id x in a
op	)
--	 
op	{
--	 
kw	break
op	;
--	 
op	}

--	    dispatch_async
op	(
--	dispatch_get_main_queue
op	(),
--	 
op	^{
--	 
kw	return
op	;
--	 
op	});

--	    
kw	return
--	 
kw	self
op	;

op	}

kw	@end

"#,
    ),
    (
        r#"objectivecpp/w10-probe"#,
        r#"objectivecpp"#,
        false,
        r#"#import <Foundation/Foundation.h>
@interface A : NSObject @end
template <class T> class B { public: T x; };
int main() { std::vector<int> v; NSString *s = @"str"; auto x = nullptr; return 0; }"#,
        r#"pp	#import 
im	<Foundation/Foundation.h>

kw	@interface
--	 A 
op	:
--	 NSObject 
kw	@end

kw	template
--	 
op	<
kw	class
--	 T
op	>
--	 
kw	class
--	 B 
op	{
--	 
kw	public
op	:
--	 T x
op	;
--	 
op	};

dt	int
--	 main
op	()
--	 
op	{
--	 std
op	::
--	vector
op	<
dt	int
op	>
--	 v
op	;
--	 NSString 
op	*
--	s 
op	=
--	 
st	@"str"
op	;
--	 
dt	auto
--	 x 
op	=
--	 nullptr
op	;
--	 
kw	return
--	 
dv	0
op	;
--	 
op	}

"#,
    ),
    (
        r#"d/w10-probe"#,
        r#"d"#,
        false,
        r#"// line comment TODO
/* block */
/+ nested /+ inner +/ comment +/
/// doc
module app.main;
import std.stdio, std.algorithm : map;
@safe pure nothrow int add(int a, int b) { return a + b; }
struct Point { int x, y; }
class Foo : Bar { override string toString() const { return "Foo"; } }
enum Color { red, green }
void main(string[] args) {
    auto n = 0x1F + 0b101 + 1_000 + 10L + 1.5e3 + 2.5f + 10UL;
    string s = "esc \n \u0041 \U0001F642" ~ r"wysiwyg\n" ~ `backtick` ~ q{token string} ~ x"41 42";
    char c = 'c'; dchar d = '\u0041';
    immutable x = [1, 2, 3].map!(a => a * 2);
    if (n is null || !true) return;
    foreach (i, v; args) { writeln(i, v); continue; }
    static if (is(T == int)) {} else {}
    scope(exit) writeln("bye");
    assert(n > 0, "msg"); mixin("int y;"); typeof(n) z = cast(int) 1.0;
    synchronized { } debug { } version(Windows) { }
}"#,
        r#"co	// line comment 
al	TODO

co	/* block */

co	/+ nested /+ inner +/ comment +/

co	///
do	 doc

pp	module
im	 app.main
op	;

pp	import
im	 std.stdio, std.algorithm : map
op	;

--	@safe 
fu	pure
--	 
fu	nothrow
--	 
dt	int
--	 add
op	(
dt	int
--	 a
op	,
--	 
dt	int
--	 b
op	)
--	 
op	{
--	 
kw	return
--	 a 
op	+
--	 b
op	;
--	 
op	}

wa	struct
--	 Point 
op	{
--	 
dt	int
--	 x
op	,
--	 y
op	;
--	 
op	}

wa	class
--	 Foo 
op	:
--	 Bar 
op	{
--	 
fu	override
--	 
bu	string
--	 toString
op	()
--	 
fu	const
--	 
op	{
--	 
kw	return
--	 
st	"Foo"
op	;
--	 
op	}
--	 
op	}

wa	enum
--	 Color 
op	{
--	 red
op	,
--	 green 
op	}

dt	void
--	 main
op	(
bu	string
op	[]
--	 args
op	)
--	 
op	{

--	    
fu	auto
--	 n 
op	=
--	 
bn	0x1F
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
fl	1.5e3
--	 
op	+
--	 
fl	2.5f
--	 
op	+
--	 
dv	10UL
op	;

--	    
bu	string
--	 s 
op	=
--	 
st	"esc 
sc	\\n
st	 
sc	\\u0041
st	 
sc	\\U0001F642
st	"
--	 
op	~
--	 
vs	r"wysiwyg\\n"
--	 
op	~
--	 
ss	`backtick`
--	 
op	~
--	 
kw	q{
--	token 
bu	string
kw	}
--	 
op	~
--	 
ss	x"41 42"
op	;

--	    
dt	char
--	 c 
op	=
--	 
ch	'c'
op	;
--	 
dt	dchar
--	 d 
op	=
--	 
ch	'
sc	\\u0041
ch	'
op	;

--	    
fu	immutable
--	 x 
op	=
--	 
op	[
dv	1
op	,
--	 
dv	2
op	,
--	 
dv	3
op	]
--	.map
op	!(
--	a 
op	=>
--	 a 
op	*
--	 
dv	2
op	);

--	    
kw	if
--	 
op	(
--	n 
at	is
--	 
at	null
--	 
op	||
--	 
op	!
at	true
op	)
--	 
kw	return
op	;

--	    
kw	foreach
--	 
op	(
--	i
op	,
--	 v
op	;
--	 args
op	)
--	 
op	{
--	 writeln
op	(
--	i
op	,
--	 v
op	);
--	 
kw	continue
op	;
--	 
op	}

--	    
fu	static
--	 
kw	if
--	 
op	(
at	is
op	(
--	T 
op	==
--	 
dt	int
op	))
--	 
op	{}
--	 
kw	else
--	 
op	{}

--	    
kw	scope
--	(
at	exit
--	) writeln
op	(
st	"bye"
op	);

--	    
at	assert
op	(
--	n 
op	>
--	 
dv	0
op	,
--	 
st	"msg"
op	);
--	 
kw	mixin
op	(
st	"int y;"
op	);
--	 
dt	typeof
op	(
--	n
op	)
--	 z 
op	=
--	 
at	cast
op	(
dt	int
op	)
--	 
fl	1.0
op	;

--	    
kw	synchronized
--	 
op	{
--	 
op	}
--	 
fu	debug
--	 
op	{
--	 
op	}
--	 
dv	version
--	(Windows) 
op	{
--	 
op	}

op	}

"#,
    ),
];
