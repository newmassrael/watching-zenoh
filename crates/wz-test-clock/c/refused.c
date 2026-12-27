// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

// The calls that wait for a time or are told of one, and that the clock does not answer. A program
// that makes one would wait on the host's clock, so the run ends and says which call it was. No
// header is included: each is defined under its name alone.

__attribute__((noreturn, visibility("hidden"))) void refuse(const char *call);

#define REFUSED(call)                                                                              \
    void call(void);                                                                               \
    void call(void) { refuse(#call); }

REFUSED(alarm)
REFUSED(ualarm)
REFUSED(setitimer)
REFUSED(timer_create)
REFUSED(timerfd_create)
REFUSED(sigtimedwait)
REFUSED(semtimedop)
REFUSED(mq_timedreceive)
REFUSED(mq_timedsend)
REFUSED(aio_suspend)
REFUSED(pthread_mutex_timedlock)
REFUSED(pthread_mutex_clocklock)
REFUSED(pthread_rwlock_timedrdlock)
REFUSED(pthread_rwlock_timedwrlock)
REFUSED(pthread_rwlock_clockrdlock)
REFUSED(pthread_rwlock_clockwrlock)
REFUSED(pthread_timedjoin_np)
REFUSED(pthread_clockjoin_np)
REFUSED(cnd_timedwait)
REFUSED(mtx_timedlock)
// The keeper reads that every thread waits from the one processor they all share with it.
REFUSED(sched_setaffinity)
REFUSED(pthread_setaffinity_np)
