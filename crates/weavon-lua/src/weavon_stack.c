/*
** The limits of the C stack of the current thread, for the walks of a
** pattern tree in 'lptree.c'.
*/

#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif

#if defined(_WIN32) && (!defined(_WIN32_WINNT) || _WIN32_WINNT < 0x0602)
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0602
#endif

#include <stdint.h>

#if defined(__APPLE__) || defined(__linux__)
#include <pthread.h>
#elif defined(_WIN32)
#include <windows.h>
#endif


/*
** Set '*low' and '*high' to the lowest address and the end of the stack
** of the current thread. Return 0 when the platform gives no limits.
*/
int weavon_stack_limits (uintptr_t *low, uintptr_t *high) {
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
