//! Clean-room language oracle probes (unit FG).

use weavon_highlight::{Registry, SourceLine, TokenType};

const CASES: &[(&str, &str, bool, &str, &str)] = &[
    (
        r#"matlab/w10-probe"#,
        r#"matlab"#,
        false,
        r#"% comment TODO
%{
block comment
%}
function [out, n] = compute(x, varargin)
%COMPUTE help text
    if nargin < 2 && ~isempty(x)
        out = zeros(3, 3) + 1.5e3 + 0x1F + 2i;
    elseif x == 1
        out = 'single quoted';
    else
        out = "double quoted";
    end
    for k = 1:numel(x)
        A = x';  B = A.' * 2;  C = [1, 2; 3 4];
    end
    while true, break; end
    switch x
        case {1, 2}
            disp('one or two');
        otherwise
            error('bad: %d', x);
    end
    try, y = inv(A); catch err, rethrow(err); end
    s = struct('a', 1); c = {1, 'two'}; f = @(t) t.^2;
    fprintf('%s\n', mat2str(A)); n = pi + Inf + NaN + eps; ...
        continued = 1;
    !shell command
end"#,
        r#"co	% comment 
al	TODO

co	%{

va	block
--	 
va	comment

co	%}

kw	function
--	 [
va	out
op	,
--	 
va	n
--	] 
op	=
--	 
va	compute
--	(
va	x
op	,
--	 
va	varargin
--	)

co	%COMPUTE help text

--	    
kw	if
--	 
va	nargin
--	 
op	<
--	 
fl	2
--	 
op	&&
--	 
op	~
va	isempty
--	(
va	x
--	)

--	        
va	out
--	 
op	=
--	 
va	zeros
--	(
fl	3
op	,
--	 
fl	3
--	) 
op	+
--	 
fl	1.5e3
--	 
op	+
--	 
fl	0
va	x1F
--	 
op	+
--	 
fl	2i
op	;

--	    
kw	elseif
--	 
va	x
--	 
op	==
--	 
fl	1

--	        
va	out
--	 
op	=
--	 
ss	'single quoted'
op	;

--	    
kw	else

--	        
va	out
--	 
op	=
--	 
st	"double quoted"
op	;

--	    
kw	end

--	    
kw	for
--	 
va	k
--	 
op	=
--	 
fl	1
op	:
va	numel
--	(
va	x
--	)

--	        
va	A
--	 
op	=
--	 
va	x
op	';
--	  
va	B
--	 
op	=
--	 
va	A
op	.'
--	 
op	*
--	 
fl	2
op	;
--	  
va	C
--	 
op	=
--	 [
fl	1
op	,
--	 
fl	2
op	;
--	 
fl	3
--	 
fl	4
--	]
op	;

--	    
kw	end

--	    
kw	while
--	 
va	true
op	,
--	 
kw	break
op	;
--	 
kw	end

--	    
kw	switch
--	 
va	x

--	        
kw	case
--	 {
fl	1
op	,
--	 
fl	2
--	}

--	            
va	disp
--	(
ss	'one or two'
--	)
op	;

--	        
kw	otherwise

--	            
va	error
--	(
ss	'bad: %d'
op	,
--	 
va	x
--	)
op	;

--	    
kw	end

--	    
kw	try
op	,
--	 
va	y
--	 
op	=
--	 
va	inv
--	(
va	A
--	)
op	;
--	 
kw	catch
--	 
va	err
op	,
--	 
va	rethrow
--	(
va	err
--	)
op	;
--	 
kw	end

--	    
va	s
--	 
op	=
--	 
va	struct
--	(
ss	'a'
op	,
--	 
fl	1
--	)
op	;
--	 
va	c
--	 
op	=
--	 {
fl	1
op	,
--	 
ss	'two'
--	}
op	;
--	 
va	f
--	 
op	=
--	 
op	@
--	(
va	t
--	) 
va	t
op	.^
fl	2
op	;

--	    
va	fprintf
--	(
ss	'%s\\n'
op	,
--	 
va	mat2str
--	(
va	A
--	))
op	;
--	 
va	n
--	 
op	=
--	 
va	pi
--	 
op	+
--	 
va	Inf
--	 
op	+
--	 
va	NaN
--	 
op	+
--	 
va	eps
op	;
--	 
op	...

--	        
va	continued
--	 
op	=
--	 
fl	1
op	;

--	    
bn	!shell command

kw	end

"#,
    ),
    (
        r#"octave/w10-probe"#,
        r#"octave"#,
        false,
        r#"# hash comment TODO
% percent comment
function y = f(x)
  y = x .^ 2 + 1.5e3;  printf("%d\n", y);
  if x != 1 && !true, disp('a'); endif
  for i = 1:3, x += 1; endfor
  unwind_protect, error("e"); unwind_protect_cleanup, end_unwind_protect
endfunction"#,
        r#"co	# hash comment 
al	TODO

co	% percent comment

cf	function
--	 y 
op	=
--	 f(x)

--	  y 
op	=
--	 x 
op	.^
--	 
fl	2
--	 
op	+
--	 
fl	1.5e3
op	;
--	  
fu	printf
--	(
st	"%d\\n"
op	,
--	 y)
op	;

--	  
cf	if
--	 x 
op	!=
--	 
fl	1
--	 
op	&&
--	 
op	!
fu	true
op	,
--	 
fu	disp
--	(
st	'a'
--	)
op	;
--	 
cf	endif

--	  
cf	for
--	 
fu	i
--	 
op	=
--	 
fl	1
op	:
fl	3
op	,
--	 x 
op	+=
--	 
fl	1
op	;
--	 
cf	endfor

--	  
cf	unwind_protect
op	,
--	 
fu	error
--	(
st	"e"
--	)
op	;
--	 
cf	unwind_protect_cleanup
op	,
--	 
cf	end_unwind_protect

cf	endfunction

"#,
    ),
    (
        r#"verilog/w10-probe"#,
        r#"verilog"#,
        false,
        r#"// line comment TODO
/* block */
`timescale 1ns / 1ps
`define WIDTH 8
`include "defs.vh"
module counter #(parameter N = 8) (
    input wire clk, input rst_n,
    output reg [N-1:0] count
);
    localparam MAX = 8'hFF;
    integer i; real r = 1.5e3;
    wire [3:0] w = 4'b10_10 & 4'd9 | 'hF;
    always @(posedge clk or negedge rst_n) begin
        if (!rst_n) count <= 0;
        else if (count == MAX) count <= {N{1'b0}};
        else count <= count + 1;
        case (count) 2'b00: ; default: ; endcase
        $display("count=%d\n", count);
        for (i = 0; i < 4; i = i + 1) #10 ;
    end
    assign w = ~count[3:0] ^ count[7:4];
    initial begin $finish; end
endmodule"#,
        r#"co	// line comment 
al	TODO

co	/* block */

ot	`timescale 1ns / 1ps

ot	`define WIDTH 8

ot	`include 
fl	"defs.vh"

kw	module
--	 counter #
op	(
dt	parameter
--	 N 
op	=
--	 
dv	8
op	)
--	 
op	(

--	    
dt	input
--	 
dt	wire
--	 clk
op	,
--	 
dt	input
--	 rst_n
op	,

--	    
dt	output
--	 
dt	reg
--	 
op	[
--	N
op	-
dv	1
op	:
dv	0
op	]
--	 count

op	);

--	    
dt	localparam
--	 MAX 
op	=
--	 
bn	8'hFF
op	;

--	    
dt	integer
--	 i
op	;
--	 
dt	real
--	 r 
op	=
--	 
fl	1.5e3
op	;

--	    
dt	wire
--	 
op	[
dv	3
op	:
dv	0
op	]
--	 w 
op	=
--	 
bn	4'b10_10
--	 
op	&
--	 
bn	4'd9
--	 
op	|
--	 
bn	'hF
op	;

--	    
kw	always
--	 
op	@(
kw	posedge
--	 clk 
dt	or
--	 
kw	negedge
--	 rst_n
op	)
--	 
kw	begin

--	        
kw	if
--	 
op	(!
--	rst_n
op	)
--	 count 
op	<=
--	 
dv	0
op	;

--	        
kw	else
--	 
kw	if
--	 
op	(
--	count 
op	==
--	 MAX
op	)
--	 count 
op	<=
--	 
op	{
--	N
op	{
bn	1'b0
op	}};

--	        
kw	else
--	 count 
op	<=
--	 count 
op	+
--	 
dv	1
op	;

--	        
kw	case
--	 
op	(
--	count
op	)
--	 
bn	2'b00
op	:
--	 
op	;
--	 
kw	default
op	:
--	 
op	;
--	 
kw	endcase

--	        
dt	$display
op	(
st	"count=%d
ch	\\n
st	"
op	,
--	 count
op	);

--	        
kw	for
--	 
op	(
--	i 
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
op	=
--	 i 
op	+
--	 
dv	1
op	)
--	 
bn	#10
--	 
op	;

--	    
kw	end

--	    
kw	assign
--	 w 
op	=
--	 
op	~
--	count
op	[
dv	3
op	:
dv	0
op	]
--	 
op	^
--	 count
op	[
dv	7
op	:
dv	4
op	];

--	    
kw	initial
--	 
kw	begin
--	 
dt	$finish
op	;
--	 
kw	end

kw	endmodule

"#,
    ),
    (
        r#"systemverilog/w10-probe"#,
        r#"systemverilog"#,
        false,
        r#"// TODO: SystemVerilog
`timescale 1ns/1ps
`define WIDTH 8
`include "defs.svh"
package demo_pkg;
  typedef enum logic [1:0] {IDLE, BUSY} state_t;
  typedef struct packed { bit ok; int count; } packet_t;
endpackage
interface bus_if(input logic clk);
  logic [7:0] data;
  modport sink (input clk, data);
endinterface
module sample(input logic clk, rst, output logic [7:0] q);
  timeunit 1ns; timeprecision 1ps;
  always_ff @(posedge clk or negedge rst) begin
    if (!rst) q <= '0;
    else q <= 8'hFF + 4'b10_10 + 12'sd3;
  end
  always_comb begin
    unique case (q)
      0: $display("q=%0h", q);
      default: $finish;
    endcase
  end
  assert property (@(posedge clk) rst |-> ##1 q != 'x);
  initial #10ns $display($bits(q), $clog2(8), $urandom_range(1, 8));
endmodule
class Packet #(parameter int N = 8);
  rand bit [N-1:0] data;
  constraint nonzero { data inside {[1:15]}; }
endclass
/* block */"#,
        r#"co	// 
al	TODO
co	: SystemVerilog

ot	`timescale
--	 
dv	1
--	ns/
dv	1
--	ps

ot	`define
--	 WIDTH 
dv	8

ot	`include
--	 
st	"defs.svh"

kw	package
--	 demo_pkg;

--	  
kw	typedef
--	 
kw	enum
--	 
kw	logic
--	 [
dv	1
--	:
dv	0
--	] {IDLE, BUSY} state_t;

--	  
kw	typedef
--	 
kw	struct
--	 
kw	packed
--	 { 
kw	bit
--	 ok; 
kw	int
--	 count; } packet_t;

kw	endpackage

kw	interface
--	 bus_if(
kw	input
--	 
kw	logic
--	 clk);

--	  
kw	logic
--	 [
dv	7
--	:
dv	0
--	] 
ot	data
--	;

--	  
kw	modport
--	 sink (
kw	input
--	 clk, 
ot	data
--	);

kw	endinterface

kw	module
--	 sample(
kw	input
--	 
kw	logic
--	 clk, rst, 
kw	output
--	 
kw	logic
--	 [
dv	7
--	:
dv	0
--	] q);

--	  
kw	timeunit
--	 
dv	1
--	ns; 
kw	timeprecision
--	 
dv	1
--	ps;

--	  
kw	always_ff
--	 @(
kw	posedge
--	 clk 
kw	or
--	 
kw	negedge
--	 rst) 
kw	begin

--	    
kw	if
--	 (!rst) q <= '0;

--	    
kw	else
--	 q <= 
bn	8'hFF
--	 + 
bn	4'b10_10
--	 + 
dv	12
--	'sd3;

--	  
kw	end

--	  
kw	always_comb
--	 
kw	begin

--	    
kw	unique
--	 
kw	case
--	 (q)

--	      
dv	0
--	: 
kw	$display
--	(
st	"q=%0h"
--	, q);

--	      
kw	default
--	: 
kw	$finish
--	;

--	    
kw	endcase

--	  
kw	end

--	  
kw	assert
--	 
kw	property
--	 (@(
kw	posedge
--	 clk) rst |-> #
bn	#1
--	 q != 'x);

--	  
kw	initial
--	 
bn	#10
--	ns 
kw	$display
--	(
kw	$bits
--	(q), 
kw	$clog2
--	(
dv	8
--	), 
dt	$urandom_range
--	(
dv	1
--	, 
dv	8
--	));

kw	endmodule

kw	class
--	 Packet #(
kw	parameter
--	 
kw	int
--	 N = 
dv	8
--	);

--	  
kw	rand
--	 
kw	bit
--	 [N-
dv	1
--	:
dv	0
--	] 
ot	data
--	;

--	  
kw	constraint
--	 nonzero { 
ot	data
--	 
kw	inside
--	 {[
dv	1
--	:
dv	15
--	]}; }

kw	endclass

co	/* block */

"#,
    ),
    (
        r#"vhdl/w10-probe"#,
        r#"vhdl"#,
        false,
        r#"-- comment TODO
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;
entity counter is
  generic (N : integer := 8);
  port (clk, rst : in std_logic; q : out unsigned(N-1 downto 0));
end entity counter;
architecture rtl of counter is
  signal cnt : unsigned(N-1 downto 0) := (others => '0');
  constant MAX : integer := 16#FF# + 2#1010# + 1_000 + 1.5e3;
  type state_t is (IDLE, RUN);
begin
  process (clk, rst)
    variable v : boolean := true;
  begin
    if rst = '1' then cnt <= (others => '0');
    elsif rising_edge(clk) and not v then cnt <= cnt + 1;
    end if;
    case cnt is when "0000" => null; when others => null; end case;
    report "value" severity note;
    for i in 0 to 3 loop exit; end loop;
  end process;
  q <= cnt; x <= X"1F"; y <= B"1010";
end architecture rtl;"#,
        r#"co	-- comment 
al	TODO

kw	library
--	 ieee;

kw	use
--	 ieee
ot	.
--	std_logic_1164
ot	.
kw	all
--	;

kw	use
--	 ieee
ot	.
--	numeric_std
ot	.
kw	all
--	;

cf	entity
--	 
dv	counter
--	 
kw	is

--	  
cf	generic
--	 (N 
ot	:
--	 
dt	integer
--	 
ot	:=
--	 
dv	8
--	);

--	  
cf	port
--	 (clk
ot	,
--	 rst 
ot	:
--	 
kw	in
--	 
dt	std_logic
--	; q 
ot	:
--	 
kw	out
--	 
dt	unsigned
--	(N
ot	-
dv	1
--	 
ot	downto
--	 
dv	0
--	));

cf	end entity counter;

cf	architecture
--	 
dv	rtl
--	 
kw	of
--	 
fu	counter
--	 
kw	is

--	  
ot	signal
--	 cnt 
ot	:
--	 
dt	unsigned
--	(N
ot	-
dv	1
--	 
ot	downto
--	 
dv	0
--	) 
ot	:=
--	 (
ot	others
--	 
ot	=>
--	 
bn	'0'
--	);

--	  
ot	constant
--	 MAX 
ot	:
--	 
dt	integer
--	 
ot	:=
--	 
dv	16
ot	#
bn	FF
ot	#
--	 
ot	+
--	 
dv	2
ot	#
bn	1010
ot	#
--	 
ot	+
--	 
dv	1_000
--	 
ot	+
--	 
dv	1
ot	.
dv	5
fl	e3
--	;

--	  
ot	type
--	 state_t 
ot	is
--	 (IDLE
ot	,
--	 RUN);

cf	begin

--	  
sc	process
--	 (clk
ot	,
--	 rst)

--	    
ot	variable
--	 v 
ot	:
--	 
dt	boolean
--	 
ot	:=
--	 
kw	true
--	;

--	  
sc	begin

--	    
cf	if
--	 rst 
ot	=
--	 
bn	'1'
--	 
cf	then
--	 cnt 
ot	<=
--	 (
ot	others
--	 
ot	=>
--	 
bn	'0'
--	);

--	    
cf	elsif
--	 
kw	rising_edge
--	(clk) 
kw	and
--	 
kw	not
--	 v 
cf	then
--	 cnt 
ot	<=
--	 cnt 
ot	+
--	 
dv	1
--	;

--	    
cf	end if;

--	    
cf	case
--	 cnt 
kw	is
--	 
cf	when
--	 
st	"0000"
--	 
ot	=>
--	 
kw	null
--	; 
cf	when
--	 
kw	others
--	 
ot	=>
--	 
kw	null
--	; 
cf	end case;

--	    
kw	report
--	 
st	"value"
--	 
kw	severity
--	 
kw	note
--	;

--	    
cf	for
--	 i 
kw	in
--	 
dv	0
--	 
ot	to
--	 
dv	3
--	 
cf	loop
--	 
cf	exit
--	; 
cf	end loop;

--	  
sc	end process;

--	  q 
ot	<=
--	 cnt; x 
ot	<=
--	 X
st	"1F"
--	; y 
ot	<=
--	 B
st	"1010"
--	;

cf	end architecture rtl;

"#,
    ),
    (
        r#"nasm/w10-probe"#,
        r#"nasm"#,
        false,
        r#"; comment TODO
section .data
    msg db "Hello, World", 0x0A, 0
    len equ $ - msg
    val dw 10h, 0b101, 17q, 1.5e3
section .text
global _start
extern printf
%define SYS_WRITE 1
%macro PRINT 2
    mov rax, %1
%endmacro
_start:
    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel msg + 4*rcx]
    mov edx, len
    syscall
.loop:
    dec ecx
    jnz .loop
    push qword [rbp-8]
    xor eax, eax
    ret"#,
        r#"co	; comment 
al	TODO

kw	section
--	 
fu	.data

--	    msg 
dt	db
--	 
st	"Hello, World"
op	,
--	 
bn	0x0A
op	,
--	 
dv	0

--	    len 
dt	equ
--	 
op	$
--	 
op	-
--	 msg

--	    val 
dt	dw
--	 
bn	10h
op	,
--	 
bn	0b101
op	,
--	 
bn	17q
op	,
--	 
fl	1.5e3

kw	section
--	 
fu	.text

kw	global
--	 _start

kw	extern
--	 printf

ot	%define
--	 SYS_WRITE 
dv	1

ot	%macro
--	 PRINT 
dv	2

--	    
kw	mov
--	 
kw	rax
op	,
--	 
op	%
dv	1

ot	%endmacro

fu	_start:

--	    
kw	mov
--	 
kw	rax
op	,
--	 SYS_WRITE

--	    
kw	mov
--	 
kw	rdi
op	,
--	 
dv	1

--	    
kw	lea
--	 
kw	rsi
op	,
--	 
op	[
kw	rel
--	 msg 
op	+
--	 
dv	4
op	*
kw	rcx
op	]

--	    
kw	mov
--	 
kw	edx
op	,
--	 len

--	    
kw	syscall

fu	.loop:

--	    
kw	dec
--	 
kw	ecx

--	    
cf	jnz
--	 
fu	.loop

--	    
kw	push
--	 
dt	qword
--	 
op	[
kw	rbp
op	-
dv	8
op	]

--	    
kw	xor
--	 
kw	eax
op	,
--	 
kw	eax

--	    
cf	ret

"#,
    ),
    (
        r#"fasm/w10-probe"#,
        r#"fasm"#,
        false,
        r#"format ELF64 executable 3
entry start
include 'io.inc'
segment readable executable
macro save reg { push reg }
struc point x, y { .x dd x
                  .y dd y }
COUNT equ 3
repeat COUNT
  nop
end repeat
start:
  mov eax, 10h  ; TODO: immediate
  MOV RAX, 0x2a
  db 'hi', "world", 0
  dw 17o, 1010b, 1.5
  dq 1.0e3
  lea rdi, [rel message]
  mov byte [rbx+rcx*4-2], -1
  test eax, eax
  jnz .loop
.loop:
  call helper
  ret
helper:
  xor r8d, r8d
  syscall
message db 'a', 0
buffer rb 16
use64
align 16
if defined COUNT
  display 'defined'
end if"#,
        r#"bu	format
--	 ELF64 executable 
dv	3

bu	entry
--	 start

bu	include
--	 
st	'io.inc'

bu	segment
--	 readable executable

pp	macro
--	 save reg 
op	{
--	 
bu	push
--	 reg 
op	}

pp	struc
--	 point x
op	,
--	 y 
op	{
--	 .x 
dt	dd
--	 x

--	                  .y 
dt	dd
--	 y 
op	}

--	COUNT equ 
dv	3

pp	repeat
--	 COUNT

--	  
bu	nop

pp	end
--	 
pp	repeat

fu	start:

--	  
bu	mov
--	 
kw	eax
op	,
--	 
bn	10h
--	  
co	; 
al	TODO
co	: immediate

--	  
bu	MOV
--	 
kw	RAX
op	,
--	 
bn	0x2a

--	  
dt	db
--	 
st	'hi'
op	,
--	 
st	"world"
op	,
--	 
dv	0

--	  
dt	dw
--	 
bn	17o
op	,
--	 
bn	1010b
op	,
--	 
fl	1.5

--	  
dt	dq
--	 
fl	1.0e3

--	  
bu	lea
--	 
kw	rdi
op	,
--	 
op	[
--	rel message
op	]

--	  
bu	mov
--	 
dt	byte
--	 
op	[
kw	rbx
op	+
kw	rcx
op	*
dv	4
op	-
dv	2
op	],
--	 
op	-
dv	1

--	  
bu	test
--	 
kw	eax
op	,
--	 
kw	eax

--	  
cf	jnz
--	 
op	.
--	loop

fu	.loop:

--	  
cf	call
--	 helper

--	  
cf	ret

fu	helper:

--	  
bu	xor
--	 r8d
op	,
--	 r8d

--	  
cf	syscall

--	message 
dt	db
--	 
st	'a'
op	,
--	 
dv	0

--	buffer 
dt	rb
--	 
dv	16

bu	use64

bu	align
--	 
dv	16

pp	if
--	 
op	defined
--	 COUNT

--	  
pp	display
--	 
st	'defined'

pp	end
--	 
pp	if

"#,
    ),
    (
        r#"gnuassembler/w10-probe"#,
        r#"gnuassembler"#,
        false,
        r#"# comment TODO
/* block */
// line
    .section .text
    .globl _start
    .type _start, @function
_start:
    movq $60, %rax      # exit
    movl $0x1F, %edi
    leaq msg(%rip), %rsi
    addl $-1, (%rbx,%rcx,4)
1:  jmp 1b
    .data
msg: .asciz "Hello\n"
    .byte 'a', 0b101, 017
    .equ LEN, . - msg"#,
        r#"co	# comment 
al	TODO

co	/* block */

op	//
--	 line

--	    
kw	.section
--	 
kw	.text

--	    
kw	.globl
--	 _start

--	    
kw	.type
--	 _start
op	,
--	 
co	@function

fu	_start:

--	    
kw	movq
--	 
dv	$60
op	,
--	 
op	%
kw	rax
--	      
co	# exit

--	    
kw	movl
--	 
dv	$0
--	x1F
op	,
--	 
op	%
kw	edi

--	    
kw	leaq
--	 msg
op	(%
kw	rip
op	),
--	 
op	%
kw	rsi

--	    
kw	addl
--	 $
op	-
dv	1
op	,
--	 
op	(%
kw	rbx
op	,%
kw	rcx
op	,
dv	4
op	)

fu	1:
--	  
cf	jmp
--	 
dv	1
--	b

--	    
kw	.data

fu	msg:
--	 
kw	.asciz
--	 
st	"Hello
sc	\\n
st	"

--	    
kw	.byte
--	 
ch	'a'
op	,
--	 
bn	0b101
op	,
--	 
bn	017

--	    
kw	.equ
--	 LEN
op	,
--	 . 
op	-
--	 msg

"#,
    ),
    (
        r#"rmarkdown/w10-probe"#,
        r#"rmarkdown"#,
        false,
        r#"---
title: "Report"
output: html_document
---

# Heading

Some *emphasis* and `inline` code with `r 1 + 1`.

```{r setup, echo=FALSE}
library(ggplot2)
x <- c(1, 2, 3)  # comment
```

```{python}
def f(x): return x
```

```bash
echo hi
```"#,
        r#"--	---

fu	title
kw	:
at	 
st	"Report"

fu	output
kw	:
at	 html_document

--	---


fu	# Heading


--	Some *emphasis* and 
in	`inline`
--	 code with 
re	`r
--	 
dv	1
--	 
sc	+
--	 
dv	1
re	`
--	.


re	```{r setup, echo=FALSE}

fu	library
--	(ggplot2)

--	x 
ot	<-
--	 
fu	c
--	(
dv	1
--	, 
dv	2
--	, 
dv	3
--	)  
co	# comment

re	```


in	```{python}

in	def f(x): return x

in	```


in	```bash

bu	echo
--	 hi

in	```

"#,
    ),
    (
        r#"quarto/w10-probe"#,
        r#"quarto"#,
        false,
        r#"---
title: "Doc"
format: html
---

## Section {#sec-a}

Text with @fig-a and `{python} 1+1`.

```{python}
#| label: fig-a
import numpy as np
x = np.arange(3)
```

```{r}
y <- 1
```

::: {.callout-note}
Note.
:::"#,
        r#"--	---

fu	title
kw	:
at	 
st	"Doc"

fu	format
kw	:
at	 html

--	---


fu	## Section {#sec-a}


--	Text with @fig-a and 
re	`{python}
--	 
dv	1
op	+
dv	1
re	`
--	.


re	```{python}

co	#| label: fig-a

im	import
--	 numpy 
im	as
--	 np

--	x 
op	=
--	 np.arange(
dv	3
--	)

re	```


re	```{r}

--	y 
ot	<-
--	 
dv	1

re	```


--	::: {.callout-note}

--	Note.

--	:::

"#,
    ),
    (
        r#"vue/w10-probe"#,
        r#"vue"#,
        false,
        r#"<template>
  <div :class="{ active: isActive }" @click="toggle">{{ message }}</div>
</template>

<script setup lang="ts">
import { ref } from 'vue'
const message = ref('Hello')
function toggle() { return 1 }
</script>

<style scoped>
.active { color: red; }
</style>"#,
        r#"dt	<
kw	template
dt	>

--	  
dt	<
kw	div
ot	 :class
op	=
st	"{ active: isActive }"
ot	 @click
op	=
st	"toggle"
dt	>
--	{{ message }}
dt	</
kw	div
dt	>

dt	</
kw	template
dt	>


dt	<
kw	script
ot	 setup lang=
st	"ts"
dt	>

im	import
--	 { ref } 
im	from
--	 
st	'vue'

kw	const
--	 message 
op	=
--	 
fu	ref
--	(
st	'Hello'
--	)

kw	function
--	 
fu	toggle
--	() { 
cf	return
--	 
dv	1
--	 }

dt	</
kw	script
dt	>


dt	<
kw	style
ot	 scoped
dt	>

fu	.active
--	 { 
kw	color
ch	:
--	 
cn	red
op	;
--	 }

dt	</
kw	style
dt	>

"#,
    ),
    (
        r#"bibtex/w10-probe"#,
        r#"bibtex"#,
        false,
        r#"% comment TODO
@string{jgm = "John MacFarlane"}
@preamble{"\newcommand{\noop}[1]{}"}
@article{doe2020,
  author    = {Doe, John and Smith, Jane},
  title     = "A {Title} with \emph{markup}",
  journal   = jgm # " Journal",
  year      = 2020,
  volume    = {12},
  pages     = {1--10},
  doi       = {10.1000/xyz},
}
@Book{key:2,
  editor = {Ed},
  note = {Nested {braces} here}
}
@comment{ignored entry}
Free text outside entries."#,
        r#"co	% comment TODO

fu	@string
--	{jgm = "John MacFarlane"}

fu	@preamble
--	{"
ch	\\newcommand
--	{
ch	\\noop
--	}[1]{}"}

va	@article
--	{
ot	doe2020
--	,

--	  
dt	author
--	    = {Doe, John and Smith, Jane},

--	  
dt	title
--	     = "
st	A {Title} with 
ch	\\emph
st	{markup}
--	",

--	  
dt	journal
--	   = 
st	jgm
--	 # "
st	 Journal
--	",

--	  
dt	year
--	      = 2020,

--	  
dt	volume
--	    = {12},

--	  
dt	pages
--	     = {1--10},

--	  
dt	doi
--	       = {10.1000/xyz},

--	}

va	@Book
--	{
ot	key:2
--	,

--	  
dt	editor
--	 = {Ed},

--	  
dt	note
--	 = {Nested {braces} here}

--	}

co	@comment{ignored entry}

co	Free text outside entries.

"#,
    ),
    (
        r#"xslt/w10-probe"#,
        r#"xslt"#,
        false,
        r#"<?xml version="1.0"?>
<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
  <!-- comment -->
  <xsl:template match="/root">
    <out><xsl:value-of select="concat(@a, ' ', count(item))"/></out>
    <xsl:if test="$x &gt; 1"><b>{$x}</b></xsl:if>
  </xsl:template>
</xsl:stylesheet>"#,
        r#"fu	<?
kw	xml
ot	 version=
st	"1.0"
fu	?>

kw	<
bu	xsl:stylesheet
ot	 version=
st	"1.0"
ot	 xmlns:xsl=
st	"http://www.w3.org/1999/XSL/Transform"
kw	>

--	  
co	<!-- comment -->

--	  
kw	<
bu	xsl:template
ot	 match=
va	"/root"
kw	>

--	    
kw	<out><
bu	xsl:value-of
ot	 select=
va	"concat(@a, 
st	' '
va	, count(item))"
kw	/></out>

--	    
kw	<
bu	xsl:if
ot	 test=
va	"$x 
dv	&gt;
va	 1"
kw	><b>
--	{$x}
kw	</b></
bu	xsl:if
kw	>

--	  
kw	</
bu	xsl:template
kw	>

kw	</
bu	xsl:stylesheet
kw	>

"#,
    ),
    (
        r#"dtd/w10-probe"#,
        r#"dtd"#,
        false,
        r#"<!-- TODO: DTD -->
<?xml version="1.0"?>
<!DOCTYPE menu [
<!ELEMENT menu (item+, note?)>
<!ELEMENT item (#PCDATA | code)*>
<!ELEMENT code ANY>
<!ELEMENT note EMPTY>
<!ATTLIST item id ID #REQUIRED
               refs IDREFS #IMPLIED
               kind (hot|cold) "hot"
               mode CDATA #FIXED 'a &amp; b'>
<!ENTITY url "https://example.invalid/">
<!ENTITY % common SYSTEM "common.dtd">
%common;
<!NOTATION png PUBLIC "image/png">
<!ENTITY icon SYSTEM "icon.png" NDATA png>
<![INCLUDE[
<!ELEMENT included EMPTY>
]]>
<![IGNORE[ arbitrary <text> ]]>
]>"#,
        r#"co	<!-- 
al	TODO
co	: DTD -->

kw	<?xml
--	 version="1.0"
kw	?>

--	<!DOCTYPE menu [

dt	<!ELEMENT
--	 
fu	menu
--	 
dv	(
fu	item
fl	+
dv	,
--	 
fu	note
fl	?
dv	)
dt	>

dt	<!ELEMENT
--	 
fu	item
--	 
dv	(
kw	#PCDATA
--	 
dv	|
--	 
fu	code
dv	)
fl	*
dt	>

dt	<!ELEMENT
--	 
fu	code
--	 
kw	ANY
dt	>

dt	<!ELEMENT
--	 
fu	note
--	 
kw	EMPTY
dt	>

dt	<!ATTLIST
--	 
fu	item
--	 
fu	id
--	 
kw	ID
--	 
kw	#REQUIRED

--	               
fu	refs
--	 
kw	IDREFS
--	 
kw	#IMPLIED

--	               
fu	kind
--	 
dv	(
fu	hot
dv	|
fu	cold
dv	)
--	 
st	"hot"

--	               
fu	mode
--	 
kw	CDATA
--	 
kw	#FIXED
--	 
st	'a 
dv	&amp;
st	 b'
dt	>

dt	<!ENTITY
--	 
fu	url
--	 
st	"https://example.invalid/"
dt	>

dt	<!ENTITY
--	 
dv	% 
fu	common
--	 
kw	SYSTEM
--	 
st	"common.dtd"
dt	>

dv	%common;

dt	<!NOTATION
--	 
fu	png
--	 
kw	PUBLIC
--	 
st	"image/png"
dt	>

dt	<!ENTITY
--	 
fu	icon
--	 
kw	SYSTEM
--	 
st	"icon.png"
--	 
kw	NDATA
--	 
fu	png
dt	>

cf	<![INCLUDE[

dt	<!ELEMENT
--	 
fu	included
--	 
kw	EMPTY
dt	>

cf	]]>

cf	<![IGNORE[
--	 arbitrary <text> 
cf	]]>

--	]>

"#,
    ),
    (
        r#"javadoc/w10-probe"#,
        r#"javadoc"#,
        false,
        r#"/**
 * TODO: Document {@code List<String>} and {@literal <tag>}.
 * A {@link java.util.List#add(Object) label} and {@linkplain String text}.
 * {@value #MAX} {@inheritDoc} {@index term} {@snippet : int x = 1; }
 * <p class="intro">HTML &amp; <b>bold</b>.</p>
 * @param <T> element type
 * @param input the value
 * @return result
 * @throws IllegalArgumentException when invalid
 * @exception IOException when absent
 * @see "A document"
 * @see java.lang.String#length()
 * @since 1.0
 * @author Name
 * @deprecated use {@link Example#other()} instead
 * @unknown custom tag
 */
@param input Outside a comment
{@code outside}"#,
        r#"co	/**

--	 
co	*
--	 
al	TODO
co	:
--	 Document 
an	{@code List<String>}
--	 and 
an	{@literal <tag>}
co	.

--	 
co	*
--	 A 
an	{@link
--	 java
an	.
--	util
an	.
--	List
an	#
--	add
an	(
--	Object
an	)
--	 label
an	}
--	 and 
an	{@linkplain
--	 String text
an	}
co	.

--	 
co	*
--	 
an	{@value
--	 
an	#
--	MAX
an	}
--	 
an	{@inheritDoc}
--	 
co	{@
--	index term
co	}
--	 
co	{@
--	snippet 
co	:
--	 int x 
co	=
--	 
co	1;
--	 
co	}

--	 
co	*
--	 
dt	<
kw	p
ot	 class
op	=
st	"intro"
dt	>
--	HTML 
dv	&amp;
--	 
dt	<
kw	b
dt	>
--	bold
dt	</
kw	b
dt	>
co	.
dt	</
kw	p
dt	>

--	 
co	*
--	 
an	@param
co	 
an	<T>
co	 
--	element type

--	 
co	*
--	 
an	@param
co	 
an	input
co	 
--	the value

--	 
co	*
--	 
an	@return
--	 result

--	 
co	*
--	 
an	@throws
co	 
an	IllegalArgumentException
co	 
--	when invalid

--	 
co	*
--	 
an	@exception
co	 
an	IOException
co	 
--	when absent

--	 
co	*
--	 
an	@see
--	 
an	"
--	A document
an	"

--	 
co	*
--	 
an	@see
--	 java
an	.
--	lang
an	.
--	String
an	#
--	length
an	()

--	 
co	*
--	 
an	@since
--	 
co	1.0

--	 
co	*
--	 
an	@author
--	 Name

--	 
co	*
--	 
an	@deprecated
--	 use 
an	{@link
--	 Example
an	#
--	other
an	()}
--	 instead

--	 
co	*
--	 
co	@
--	unknown custom tag

--	 
co	*/

--	@param input Outside a comment

--	{@code outside}

"#,
    ),
    (
        r#"rhtml/w10-probe"#,
        r#"rhtml"#,
        false,
        r#"<!DOCTYPE html>
<!-- TODO: HTML -->
<%# ERB comment %>
<section class="<%= css_class %>">
  <% if user %>
    <p><%= user.name %></p>
    <%= "Hello #{user.name}" %>
    <%- items.each do |item| -%>
      <%= item %>
    <% end %>
  <% else %>
    <p>Guest &amp; friend</p>
  <% end %>
  <%%= escaped %>
</section>
<script>const n = <%= count %>;</script>
<style>.card { color: red; }</style>"#,
        r#"dt	<!DOCTYPE 
--	html
dt	>

co	<!-- 
al	TODO
co	: HTML -->

dt	<%
ex	# 
cn	ERB
ex	 comment 
dt	%>

kw	<section
--	 
er	class
ot	=
st	"
dt	<%=
ex	 css_class 
dt	%>
st	"
kw	>

--	  
dt	<%
ex	 
kw	if
ex	 user 
dt	%>

--	    
kw	<p>
dt	<%=
ex	 user
at	.name
ex	 
dt	%>
kw	</p>

--	    
dt	<%=
ex	 
st	"Hello 
sc	#{
--	user
at	.name
sc	}
st	"
ex	 
dt	%>

--	    
dt	<%-
ex	 items
at	.each
ex	 
kw	do
ex	 
ch	|
ex	item
ch	|
ex	 
dt	-%>

--	      
dt	<%=
ex	 item 
dt	%>

--	    
dt	<%
ex	 
kw	end
ex	 
dt	%>

--	  
dt	<%
kw	 else 
dt	%>

--	    
kw	<p>
--	Guest 
dv	&amp;
--	 friend
kw	</p>

--	  
dt	<%
ex	 
kw	end
ex	 
dt	%>

--	  
dt	<%
ch	%=
ex	 escaped 
dt	%>

kw	</section>

kw	<script>const
--	 n 
op	=
--	 
dt	<%=
ex	 count 
dt	%>
op	;
kw	</script>

kw	<style>
fu	.card
--	 { 
kw	color
ch	:
--	 
cn	red
op	;
--	 }
kw	</style>

"#,
    ),
    (
        r#"hamlet/w10-probe"#,
        r#"hamlet"#,
        false,
        r#"$doctype 5
$# TODO: template comment
<div .notice #main data-name=#{name}>
  $if visible
    <p>#{name} &amp; _{MsgHello}
  $elseif pending
    <a href=@{HomeR}>Home
  $else
    ^{fallback}
  $forall item <- items
    <span>#{item}
  $maybe n <- number
    <strong>#{n}
  $nothing
    <em>none
  $with item <- first
    <p :enabled:.active>#{item}
  $case choice
    $of Just value
      <a href=@?{(SearchR, params)}>#{value}
    $of Nothing
      <p>No match
  <input disabled>
  <div *{attrs}>
<!-- HTML comment -->
<script>const n = 1;</script>
<style>.notice { color: red; }</style>"#,
        r#"kw	$
er	doctype
--	 
er	5

kw	$
er	#
--	 
er	TODO:
--	 
er	template
--	 
er	comment

kw	<div 
st	.notice
kw	 
er	#main
kw	 
er	data-name=#{name}
kw	>

--	  
kw	$
er	if
--	 
er	visible

--	    
kw	<p>#{
--	name
kw	}
--	 &amp; 
kw	_{
dt	MsgHello
kw	}

--	  
kw	$
er	elseif
--	 
er	pending

--	    
kw	<a 
er	href=@{HomeR}
kw	>
--	Home

--	  
kw	$
er	else

--	    
kw	^{
--	fallback
kw	}

--	  
kw	$
er	forall
--	 
er	item
--	 
er	<-
--	 
er	items

--	    
kw	<span>#{
--	item
kw	}

--	  
kw	$
er	maybe
--	 
er	n
--	 
er	<-
--	 
er	number

--	    
kw	<strong>#{
--	n
kw	}

--	  
kw	$
er	nothing

--	    
kw	<em>
--	none

--	  
kw	$
er	with
--	 
er	item
--	 
er	<-
--	 
er	first

--	    
kw	<p 
er	:enabled:
st	.active
kw	>#{
--	item
kw	}

--	  
kw	$
er	case
--	 
er	choice

--	    
kw	$
er	of
--	 
er	Just
--	 
er	value

--	      
kw	<a 
er	href=@?{(SearchR,
kw	 
er	params)}
kw	>#{
--	value
kw	}

--	    
kw	$
er	of
--	 
er	Nothing

--	      
kw	<p>
--	No match

--	  
kw	<input 
er	disabled
kw	>

--	  
kw	<div 
er	*{attrs}
kw	>

--	<!-- HTML comment -->

kw	<script>
--	const n = 1;</script>

kw	<style>
--	.notice { color: red; }</style>

"#,
    ),
    (
        r#"haml/w10-probe"#,
        r#"haml"#,
        false,
        r##"!!!
-# TODO: Haml comment
/ HTML comment
%section#main.notice{class: css_class}
  %p(title="A title") Hello #{user.name}
  %p= user.name
  %p!= raw_html
  %p&= escaped_html
  - if user
    = "Hello #{user.name}"
  - else
    .empty Guest
  %input{disabled: true}/
  %a(href="/home")> Home
  :plain
    No interpolation here
  :javascript
    const name = "#{user.name}";
  :css
    .notice { color: red; }
  :markdown
    # Heading
  :escaped
    <b>Literal</b>"##,
        r##"dt	!!!

co	-# TODO: Haml comment

co	/ HTML comment

kw	%section
fl	#main.notice
pp	{
wa	class:
--	 css_class
pp	}

--	  
kw	%p
pp	(
--	title
op	=
st	"A title"
pp	)
--	 Hello 
sc	#{
--	user
at	.name
sc	}

--	  
kw	%p=
--	 user
at	.name

--	  
kw	%p!=
--	 raw_html

--	  
kw	%p&=
--	 escaped_html

--	  
kw	-
--	 
cf	if
--	 user

--	    
kw	=
--	 
st	"Hello 
sc	#{
--	user
at	.name
sc	}
st	"

--	  
kw	-
--	 
cf	else

--	    
dv	.empty
--	 Guest

--	  
kw	%input
pp	{
wa	disabled:
--	 
dv	true
pp	}
kw	/

--	  
kw	%a
pp	(
--	href
op	=
st	"/home"
pp	)
kw	>
--	 Home

ot	  :plain

--	    No interpolation here

ot	  :javascript

--	    const name = "#{user.name}";

ot	  :css

--	    
fu	.notice
--	 { 
kw	color
ch	:
--	 
cn	red
op	;
--	 }

ot	  :markdown

--	    # Heading

ot	  :escaped

--	    <b>Literal</b>

"##,
    ),
    (
        r#"orgmode/w10-hamlet"#,
        r#"orgmode"#,
        false,
        r#"#+BEGIN_SRC hamlet
<p>WaveTenProbeMarker #{name}
$if visible
  <b>Yes
#+END_SRC"#,
        r#"in	#+BEGIN_SRC h
--	amlet

op	<
--	p
op	>
--	WaveTenProbeMarker #
op	{
--	name
op	}

--	$if visible

--	  
op	<
--	b
op	>
--	Yes

in	#+END_SRC

"#,
    ),
    (
        r#"orgmode/w10-matlab"#,
        r#"orgmode"#,
        false,
        r#"#+BEGIN_SRC matlab
WaveTenProbeMarker = zeros(2);
disp('ready')
#+END_SRC"#,
        r#"in	#+BEGIN_SRC matlab

va	WaveTenProbeMarker
--	 
op	=
--	 
va	zeros
--	(
fl	2
--	)
op	;

va	disp
--	(
ss	'ready'
--	)

in	#+END_SRC

"#,
    ),
    (
        r#"orgmode/w10-ruby"#,
        r#"orgmode"#,
        false,
        r#"#+BEGIN_SRC ruby
WaveTenProbeMarker = 42
puts "ready"
#+END_SRC"#,
        r#"in	#+BEGIN_SRC ruby

dt	WaveTenProbeMarker
--	 
op	=
--	 
dv	42

fu	puts
--	 
st	"ready"

in	#+END_SRC

"#,
    ),
    (
        r#"orgmode/w10-rhtml"#,
        r#"orgmode"#,
        false,
        r#"#+BEGIN_SRC rhtml
<p><%= WaveTenProbeMarker %></p>
#+END_SRC"#,
        r#"in	#+BEGIN_SRC rhtml

--	<p><%= WaveTenProbeMarker %></p>

--	#+END_SRC

"#,
    ),
    (
        r#"orgmode/w10-erb"#,
        r#"orgmode"#,
        false,
        r#"#+BEGIN_SRC erb
<p><%= WaveTenProbeMarker %></p>
#+END_SRC"#,
        r#"in	#+BEGIN_SRC erb

kw	<p>
dt	<%=
ex	 
dt	WaveTenProbeMarker
ex	 
dt	%>
kw	</p>

in	#+END_SRC

"#,
    ),
];

fn dump(lines: Option<Vec<SourceLine>>, inline: bool) -> String {
    let Some(lines) = lines else {
        return "NOT-HIGHLIGHTED\n".to_string();
    };
    let lines: Vec<SourceLine> = if inline {
        let mut one = Vec::new();
        for (i, line) in lines.into_iter().enumerate() {
            if i > 0 {
                one.push((TokenType::Normal, "\n".to_string()));
            }
            one.extend(line);
        }
        vec![one]
    } else {
        lines
    };
    let mut out = String::new();
    for line in lines {
        let mut tokens: Vec<(&str, String)> = Vec::new();
        for (t, text) in line {
            let class = match t.html_class() {
                "" => "--",
                class => class,
            };
            match tokens.last_mut() {
                _ if class == "--" && text.is_empty() => {}
                Some(last) if class == "--" && last.0 == "--" => last.1.push_str(&text),
                _ => tokens.push((class, text)),
            }
        }
        for (class, text) in tokens {
            let text = text.replace('\\', "\\\\").replace('\t', "\\t");
            out.push_str(&format!("{class}\t{text}\n"));
        }
        out.push('\n');
    }
    out
}

#[test]
fn clean_languages_give_the_tokens_of_the_oracle() {
    let registry = Registry::embedded();
    let mut failed = Vec::new();
    for (name, classes, inline, code, expected) in CASES {
        let classes: Vec<String> = classes.split(',').map(str::to_string).collect();
        let lines = registry
            .highlight_classes(&classes, code, 128)
            .and_then(Result::ok)
            .map(|c| c.lines);
        let got = dump(lines, *inline);
        if got.trim_end() != expected.trim_end() {
            failed.push(format!("{name}:\n{got}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
