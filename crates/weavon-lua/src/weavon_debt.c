/*
** On some systems a read of a thread-local value is a function call. So
** an instruction reads the debt of its thread only while the shared count
** 'weavon_due_threads' is not 0.
*/

#include "lstate.h"
#include "ldo.h"
#include "weavon_poll.h"

#define WEAVON_TOKEN_STEPS	16

WEAVON_TLS unsigned long long weavon_work_debt = 0;
static WEAVON_TLS global_State *weavon_debt_owner = NULL;

static WEAVON_TLS int weavon_counted = 0;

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


static void weavon_set_due (void) {
  if (!weavon_counted) {
    weavon_counted = 1;
    weavon_count_due(1);
  }
  weavon_poll_counter |= WEAVON_POLL_MASK;
}


static void weavon_clear_debt (void) {
  weavon_work_debt = 0;
  if (weavon_counted) {
    weavon_counted = 0;
    weavon_count_due(-1);
  }
}


static void weavon_add_debt (size_t steps) {
  if (steps == 0)
    return;
  weavon_work_debt += steps;
  if (weavon_work_debt >= WEAVON_DEBT_STEP)
    weavon_set_due();
}


static void weavon_owe (lua_State *L, size_t steps) {
  if (steps == 0)
    return;
  if (weavon_debt_owner != G(L)) {
    if (weavon_debt_owner != NULL)
      weavon_clear_debt();
    weavon_debt_owner = G(L);
  }
  weavon_add_debt(steps);
}


unsigned long long weavon_take_debt (lua_State *L) {
  unsigned long long debt = 0;
  if (weavon_debt_owner == G(L) || weavon_debt_owner == NULL)
    debt = weavon_work_debt;
  weavon_debt_owner = G(L);
  weavon_clear_debt();
  return debt;
}


static void weavon_pay_debt (lua_State *L, CallInfo *ci) {
  if (weavon_work_debt < WEAVON_DEBT_STEP)
    return;
  ptrdiff_t top = savestack(L, L->top.p);
  ptrdiff_t ci_top = savestack(L, ci->top.p);
  if (L->top.p < ci->top.p)
    L->top.p = ci->top.p;  /* the collector marks the stack only up to 'top' */
  weavon_charge_work(L, 0);
  ci->top.p = restorestack(L, ci_top);
  L->top.p = restorestack(L, top);
}


static void weavon_forget_debt (global_State *g) {
  if (weavon_debt_owner == g) {
    weavon_debt_owner = NULL;
    weavon_clear_debt();
  }
}
