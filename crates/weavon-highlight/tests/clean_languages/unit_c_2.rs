use super::Case;

pub(super) const CASES: &[Case] = &[
    (
        r#"glsl/w10-probe"#,
        r#"glsl"#,
        false,
        r#"// line comment TODO
/* block */
#version 330 core
#define PI 3.14159
layout(location = 0) in vec3 aPos;
uniform mat4 model;
out vec4 FragColor;
in vec2 TexCoord;
uniform sampler2D tex;
struct Light { vec3 pos; float intensity; };
void main() {
    vec4 c = texture(tex, TexCoord) * vec4(1.0, 0.5f, 0.0, 1.0);
    float d = length(aPos.xyz) + 0x1F + 1.5e3 + 10u;
    if (d > PI && !gl_FrontFacing) discard;
    for (int i = 0; i < 4; i++) { c.rgb += max(dot(normalize(aPos), vec3(0)), 0.0); }
    gl_Position = model * vec4(aPos, 1.0);
    FragColor = mix(c, vec4(1), smoothstep(0.0, 1.0, d));
    bool b = true; return;
}"#,
        r#"co	// line comment 
al	TODO

co	/* block */

pp	#version 330 core

pp	#define PI 3.14159

kw	layout
op	(
dt	location
--	 
op	=
--	 
dv	0
op	)
--	 
dt	in
--	 
dt	vec3
--	 aPos
op	;

kw	uniform
--	 
dt	mat4
--	 model
op	;

dt	out
--	 
dt	vec4
--	 FragColor
op	;

dt	in
--	 
dt	vec2
--	 TexCoord
op	;

kw	uniform
--	 
dt	sampler2D
--	 tex
op	;

kw	struct
--	 Light 
op	{
--	 
dt	vec3
--	 pos
op	;
--	 
dt	float
--	 intensity
op	;
--	 
op	};

dt	void
--	 
fu	main
op	()
--	 
op	{

--	    
dt	vec4
--	 c 
op	=
--	 
bu	texture
op	(
--	tex
op	,
--	 TexCoord
op	)
--	 
op	*
--	 
dt	vec4
op	(
fl	1.0
op	,
--	 
fl	0.5
--	f
op	,
--	 
fl	0.0
op	,
--	 
fl	1.0
op	);

--	    
dt	float
--	 d 
op	=
--	 
bu	length
op	(
--	aPos
op	.
fu	xyz
op	)
--	 
op	+
--	 
bn	0x1F
--	 
op	+
--	 
fl	1.5e3
--	 
op	+
--	 
dv	10
--	u
op	;

--	    
kw	if
--	 
op	(
--	d 
op	>
--	 PI 
op	&&
--	 
op	!
bu	gl_FrontFacing
op	)
--	 
kw	discard
op	;

--	    
kw	for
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
dv	4
op	;
--	 i
op	++)
--	 
op	{
--	 c
op	.
fu	rgb
--	 
op	+=
--	 
bu	max
op	(
bu	dot
op	(
bu	normalize
op	(
--	aPos
op	),
--	 
dt	vec3
op	(
dv	0
op	)),
--	 
fl	0.0
op	);
--	 
op	}

--	    
bu	gl_Position
--	 
op	=
--	 model 
op	*
--	 
dt	vec4
op	(
--	aPos
op	,
--	 
fl	1.0
op	);

--	    FragColor 
op	=
--	 
bu	mix
op	(
--	c
op	,
--	 
dt	vec4
op	(
dv	1
op	),
--	 
bu	smoothstep
op	(
fl	0.0
op	,
--	 
fl	1.0
op	,
--	 d
op	));

--	    
dt	bool
--	 b 
op	=
--	 
kw	true
op	;
--	 
kw	return
op	;

op	}

"#,
    ),
    (
        r#"opencl/w10-probe"#,
        r#"opencl"#,
        false,
        r#"// TODO: OpenCL C
#pragma OPENCL EXTENSION cl_khr_fp64 : enable
#define SCALE 0x1.fp2f
typedef struct { float3 rgb; } Pixel;
__constant uint mask = 0xFFu;
__kernel __attribute__((reqd_work_group_size(4, 1, 1)))
void sample(__global float4 *out, __local int *scratch, read_only image2d_t img) {
    const sampler_t s = CLK_NORMALIZED_COORDS_FALSE | CLK_ADDRESS_CLAMP | CLK_FILTER_NEAREST;
    size_t i = get_global_id(0);
    float4 p = read_imagef(img, s, (int2)(i, 0));
    barrier(CLK_LOCAL_MEM_FENCE);
    atomic_add(scratch, 1); mem_fence(CLK_GLOBAL_MEM_FENCE);
    if (i != 0) out[i] = native_sin(p) + convert_float4_sat(p);
    printf("pixel %u\n", (uint)i);
}
kernel void other(global int *x, local int *y, constant int *z, private int w) {}
half h; double d; uchar u; bool b = true; event_t e; atomic_int a;
/* block */"#,
        r#"co	// 
al	TODO
co	: OpenCL C

ot	#pragma OPENCL EXTENSION cl_khr_fp64 : enable

ot	#define SCALE 0x1.fp2f

kw	typedef
--	 
kw	struct
--	 
op	{
--	 
dt	float3
--	 rgb
op	;
--	 
op	}
--	 Pixel
op	;

kw	__constant
--	 
dt	uint
--	 mask 
op	=
--	 
bn	0xFF
--	u
op	;

kw	__kernel
--	 __attribute__
op	((
--	reqd_work_group_size
op	(
dv	4
op	,
--	 
dv	1
op	,
--	 
dv	1
op	)))

dt	void
--	 sample
op	(
kw	__global
--	 
dt	float4
--	 
op	*
--	out
op	,
--	 
kw	__local
--	 
dt	int
--	 
op	*
--	scratch
op	,
--	 
kw	read_only
--	 
dt	image2d_t
--	 img
op	)
--	 
op	{

--	    
dt	const
--	 
dt	sampler_t
--	 s 
op	=
--	 CLK_NORMALIZED_COORDS_FALSE 
op	|
--	 CLK_ADDRESS_CLAMP 
op	|
--	 CLK_FILTER_NEAREST
op	;

--	    size_t i 
op	=
--	 get_global_id
op	(
dv	0
op	);

--	    
dt	float4
--	 p 
op	=
--	 read_imagef
op	(
--	img
op	,
--	 s
op	,
--	 
op	(
dt	int2
op	)(
--	i
op	,
--	 
dv	0
op	));

--	    barrier
op	(
--	CLK_LOCAL_MEM_FENCE
op	);

--	    atomic_add
op	(
--	scratch
op	,
--	 
dv	1
op	);
--	 mem_fence
op	(
--	CLK_GLOBAL_MEM_FENCE
op	);

--	    
kw	if
--	 
op	(
--	i 
op	!=
--	 
dv	0
op	)
--	 out
op	[
--	i
op	]
--	 
op	=
--	 native_sin
op	(
--	p
op	)
--	 
op	+
--	 convert_float4_sat
op	(
--	p
op	);

--	    printf
op	(
st	"pixel %u
ch	\\n
st	"
op	,
--	 
op	(
dt	uint
op	)
--	i
op	);

op	}

kw	kernel
--	 
dt	void
--	 other
op	(
kw	global
--	 
dt	int
--	 
op	*
--	x
op	,
--	 
kw	local
--	 
dt	int
--	 
op	*
--	y
op	,
--	 
kw	constant
--	 
dt	int
--	 
op	*
--	z
op	,
--	 
kw	private
--	 
dt	int
--	 w
op	)
--	 
op	{}

dt	half
--	 h
op	;
--	 
dt	double
--	 d
op	;
--	 
dt	uchar
--	 u
op	;
--	 
dt	bool
--	 b 
op	=
--	 true
op	;
--	 
dt	event_t
--	 e
op	;
--	 atomic_int a
op	;

co	/* block */

"#,
    ),
    (
        r#"protobuf/w10-probe"#,
        r#"protobuf"#,
        false,
        r#"// line comment TODO
/* block */
syntax = "proto3";
package example.v1;
import "google/protobuf/timestamp.proto";
option java_package = "com.example";
message Person {
  string name = 1;
  int32 id = 2 [deprecated = true];
  repeated string emails = 3;
  map<string, int64> scores = 4;
  optional bool active = 5;
  oneof contact { string phone = 6; bytes raw = 7; }
  enum Kind { UNKNOWN = 0; ADMIN = 1; }
  reserved 8, 9 to 11; reserved "foo";
  double d = 12; float f = 13; uint64 u = 14; sint32 s = 15; fixed32 x = 16; google.protobuf.Timestamp ts = 17;
}
service Greeter { rpc SayHello (Req) returns (stream Resp) {} }"#,
        r#"co	// line comment 
al	TODO

co	/* block */

--	syntax 
op	=
--	 
st	"proto3"
--	;

kw	package
--	 example.v1;

kw	import
--	 
st	"google/protobuf/timestamp.proto"
--	;

kw	option
--	 java_package 
op	=
--	 
st	"com.example"
--	;

kw	message
--	 Person {

--	  
dt	string
--	 name 
op	=
--	 
dv	1
--	;

--	  
dt	int32
--	 id 
op	=
--	 
dv	2
--	 [deprecated 
op	=
--	 
kw	true
--	];

--	  
kw	repeated
--	 
dt	string
--	 emails 
op	=
--	 
dv	3
--	;

--	  map<
dt	string
--	, 
dt	int64
--	> scores 
op	=
--	 
dv	4
--	;

--	  
kw	optional
--	 
dt	bool
--	 active 
op	=
--	 
dv	5
--	;

--	  
kw	oneof
--	 contact { 
dt	string
--	 phone 
op	=
--	 
dv	6
--	; 
dt	bytes
--	 raw 
op	=
--	 
dv	7
--	; }

--	  
kw	enum
--	 Kind { UNKNOWN 
op	=
--	 
dv	0
--	; ADMIN 
op	=
--	 
dv	1
--	; }

--	  
kw	reserved
--	 
dv	8
--	, 
dv	9
--	 to 
dv	11
--	; 
kw	reserved
--	 
st	"foo"
--	;

--	  
dt	double
--	 d 
op	=
--	 
dv	12
--	; 
dt	float
--	 f 
op	=
--	 
dv	13
--	; 
dt	uint64
--	 u 
op	=
--	 
dv	14
--	; 
dt	sint32
--	 s 
op	=
--	 
dv	15
--	; 
dt	fixed32
--	 x 
op	=
--	 
dv	16
--	; google.protobuf.Timestamp ts 
op	=
--	 
dv	17
--	;

--	}

kw	service
--	 Greeter { 
kw	rpc
--	 SayHello (Req) 
kw	returns
--	 (stream Resp) {} }

"#,
    ),
    (
        r#"d/delimited-strings"#,
        r#"d"#,
        false,
        r#"import a,
 b;
auto x = q"EOF
raw text
EOF";
auto y = q"/text/";
auto z = q"(left (part) right)";
auto t = q{nested { int } "}" };"#,
        r#"pp	import
im	 a,

im	 b
op	;

fu	auto
--	 x 
op	=
--	 
kw	q"EOF

vs	raw text

kw	EOF"
op	;

fu	auto
--	 y 
op	=
--	 
kw	q"/
vs	text
kw	/"
op	;

fu	auto
--	 z 
op	=
--	 
kw	q"(
vs	left (part) right
kw	)"
op	;

fu	auto
--	 t 
op	=
--	 
kw	q{
--	nested 
op	{
--	 
dt	int
--	 
op	}
--	 
st	"}"
--	 
kw	}
op	;

"#,
    ),
    (
        r#"scala/interpolators"#,
        r#"scala"#,
        false,
        r#"s"""$name
${value}"""
raw"$name \n"
f"$n%2.3f"
/** @param name text */"#,
        r#"ss	s"""$name

ss	${
--	value
ss	}"""

vs	raw"
ss	$name
st	 \\n
vs	"

ss	f"$n%2.3f"

co	/** 
an	@param
co	 
an	name
co	 
--	text 
co	*/

"#,
    ),
    (
        r#"groovy/slashy-strings"#,
        r#"groovy"#,
        false,
        r#"def r = /one
two ${x} \d/
def s = $/$$ ${x} $/ /$
a / b"#,
        r#"dt	def
--	 r 
op	=
--	 
st	/one

st	two 
ss	${
--	x
ss	}
st	 
er	\\d
st	/

dt	def
--	 s 
op	=
--	 
st	$/
sc	$$
st	 
ss	${
--	x
ss	}
st	 
sc	$/
st	 /$

--	a 
op	/
--	 b

"#,
    ),
    (
        r#"opencl/directives"#,
        r#"opencl"#,
        false,
        r#"#include <a.h> // TODO
#define F 1 // TODO
#define WRAP \
  7
#unknown
float4 p = 1.0f;"#,
        r#"ot	#include <a.h> 
co	// 
al	TODO

ot	#define F 1 // TODO

ot	#define WRAP \\

ot	  7

er	#unknown

dt	float4
--	 p 
op	=
--	 
fl	1.0f
op	;

"#,
    ),
    (
        r#"objectivecpp/directives"#,
        r#"objectivecpp"#,
        false,
        r#"#import <a.h> // TODO
#define X 2 // TODO
std::vector<int> v;
if (true) throw 1.0f;"#,
        r#"pp	#import 
im	<a.h>
pp	 
co	// 
al	TODO

pp	#define X 2 // TODO

--	std
op	::
--	vector
op	<
dt	int
op	>
--	 v
op	;

kw	if
--	 
op	(
kw	true
op	)
--	 
kw	throw
--	 
fl	1.0f
op	;

"#,
    ),
];
