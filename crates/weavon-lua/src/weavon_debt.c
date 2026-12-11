/*
** The work that the Lua core does inside one instruction or one call: a
** compare, a hash or a copy of a long string, a conversion of a string to
** a number, a move of many values, and the parse of a chunk. The core adds
** the steps of that work to a debt where it cannot raise an error. When
** the debt of a thread reaches WEAVON_DEBT_STEP, the next instruction of a
** Lua function, the next poll of a C loop and the next token of a parse
** pay it (`build.rs`). The next charge of the state pays a smaller debt.
** `build.rs` includes this file before the C files of Lua in the one C
** file of Lua, so it reads the state of Lua directly.
**
** A thread has one debt. It belongs to the global state that last added
** steps from a place that knows the state. A place that does not know the
** state adds to the same debt. A state that pays drops the debt of a
** different state, so a state never pays the work of a different state.
**
** An instruction reads the debt of its thread only while one or more
** threads have a due debt, because a read of a value of the thread is a
** call on some systems. 'weavon_due_threads' counts these threads.
*/

#include "lstate.h"
#include "ldo.h"
#include "weavon_poll.h"

/* the steps of one token of a parse */
#define WEAVON_TOKEN_STEPS	16

WEAVON_TLS unsigned long long weavon_work_debt = 0;
static WEAVON_TLS global_State *weavon_debt_owner = NULL;

static WEAVON_TLS int weavon_counted = 0;  /* is this thread counted? */

#if defined(_MSC_VER) && !defined(__clang__)
#include <intrin.h>
static volatile long weavon_due_threads = 0;
#define weavon_any_due()	(weavon_due_threads != 0)
#define weavon_count_due(n)	_InterlockedExchangeAdd(&weavon_due_threads, (n))
#else
static int weavon_due_threads = 0;
#define weavon_any_due() \
	(__atomic_load_n(&weavon_due_threads, __ATOMIC_RELAXED) != 0)
#define weavon_count_due(n) \
	__atomic_fetch_add(&weavon_due_threads, (n), __ATOMIC_RELAXED)
#endif


/* the debt of this thread is due */
static void weavon_set_due (void) {
  if (!weavon_counted) {
    weavon_counted = 1;
    weavon_count_due(1);
  }
  weavon_poll_counter |= 1023u;  /* the next poll of a C loop pays */
}


/* the debt of this thread is paid or dropped */
static void weavon_clear_debt (void) {
  weavon_work_debt = 0;
  if (weavon_counted) {
    weavon_counted = 0;
    weavon_count_due(-1);
  }
}


/* add 'steps' from a place that does not know the state */
static void weavon_add_debt (size_t steps) {
  if (steps == 0)
    return;
  weavon_work_debt += steps;
  if (weavon_work_debt >= WEAVON_DEBT_STEP)
    weavon_set_due();
}


/* add 'steps' to the debt of the state of 'L' */
static void weavon_owe (lua_State *L, size_t steps) {
  if (steps == 0)
    return;
  if (weavon_debt_owner != G(L)) {
    weavon_debt_owner = G(L);
    weavon_clear_debt();
  }
  weavon_add_debt(steps);
}


/* remove the debt of the state of 'L' and return it */
unsigned long long weavon_take_debt (lua_State *L) {
  unsigned long long debt = (weavon_debt_owner == G(L)) ? weavon_work_debt : 0;
  weavon_debt_owner = G(L);
  weavon_clear_debt();
  return debt;
}


/* pay a due debt of the state of 'L' between two instructions of 'ci' */
static void weavon_pay_debt (lua_State *L, CallInfo *ci) {
  if (weavon_work_debt < WEAVON_DEBT_STEP)
    return;  /* the due debt is of a different thread */
  ptrdiff_t top = savestack(L, L->top.p);
  if (L->top.p < ci->top.p)
    L->top.p = ci->top.p;  /* protect the registers of the function */
  weavon_charge_work(L, 0);
  L->top.p = restorestack(L, top);
}


/* drop the debt of a state that closes */
static void weavon_forget_debt (global_State *g) {
  if (weavon_debt_owner == g) {
    weavon_debt_owner = NULL;
    weavon_clear_debt();
  }
}
