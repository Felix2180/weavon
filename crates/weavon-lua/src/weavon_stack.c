/*
** The C stack that is left on the current thread, for the C calls of Lua
** and for the walks of a pattern tree in 'lptree.c'.
*/

#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif

#if defined(_WIN32) && (!defined(_WIN32_WINNT) || _WIN32_WINNT < 0x0602)
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0602
#endif

#include <stddef.h>
#include <stdint.h>

#include "weavon_poll.h"

#if defined(__APPLE__) || defined(__linux__)
#include <pthread.h>
#elif defined(_WIN32)
#include <windows.h>
#endif


/*
** Set '*low' and '*high' to the lowest address and the end of the stack
** of the current thread. Return 0 when the platform gives no limits.
*/
static int stack_limits (uintptr_t *low, uintptr_t *high) {
#if defined(__APPLE__)
  pthread_t self = pthread_self();
  *high = (uintptr_t)pthread_get_stackaddr_np(self);
  *low = *high - pthread_get_stacksize_np(self);
  return 1;
#elif defined(__linux__)
  pthread_attr_t attr;
  void *address;
  size_t size;
  int known = 0;
  if (pthread_getattr_np(pthread_self(), &attr) != 0)
    return 0;
  if (pthread_attr_getstack(&attr, &address, &size) == 0) {
    *low = (uintptr_t)address;
    *high = *low + size;
    known = 1;
  }
  pthread_attr_destroy(&attr);
  return known;
#elif defined(_WIN32)
  ULONG_PTR stack_low, stack_high;
  GetCurrentThreadStackLimits(&stack_low, &stack_high);
  *low = (uintptr_t)stack_low;
  *high = (uintptr_t)stack_high;
  return 1;
#else
  (void)low;
  (void)high;
  return 0;
#endif
}


/*
** The stack of the current thread, from 'stack_low' to 'stack_high'. Both
** are 0 when the thread gives no limits.
*/
static WEAVON_TLS int stack_read;
static WEAVON_TLS uintptr_t stack_low;
static WEAVON_TLS uintptr_t stack_high;


/*
** Return the bytes of the stack of the current thread below 'at', or
** SIZE_MAX when the thread gives no limits or when 'at' is not on the
** stack of the thread, as in a coroutine of the host.
*/
size_t weavon_stack_left (const void *at) {
  uintptr_t address = (uintptr_t)at;
  if (!stack_read) {
    uintptr_t low, high;
    stack_read = 1;
    if (stack_limits(&low, &high) && low < high) {
      stack_low = low;
      stack_high = high;
    }
  }
  if (stack_low < address && address <= stack_high)
    return address - stack_low;
  return SIZE_MAX;
}
