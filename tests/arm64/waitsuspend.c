// tests/arm64/waitsuspend.c (arm64sim): suspending a thread that waits in sem_wait or __ulock_wait doesn't end its wait. Darling
// suspends a thread with a Linux signal of its own, and these waits end with EINTR after a handler of the application
// (probe sigblock): only after one of those. XNU suspends a thread without a signal, so a program would see an EINTR there
// that Apple's simulator never gives. A thread waits; it is suspended and resumed 300 times; then it is woken. One line per
// call, ok or BAD; the exit status is the number of BAD lines.
#include <errno.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <pthread.h>
#include <semaphore.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

extern int __ulock_wait(uint32_t op, void* addr, uint64_t value, uint32_t timeout_us);
extern int __ulock_wake(uint32_t op, void* addr, uint64_t value);
enum { ROUNDS = 300, COMPARE_AND_WAIT = 1, COMPARE_AND_WAIT64 = 5 };

static sem_t* sem;
static uint64_t word;
static _Atomic int waiting, ended, eintr;

static uint32_t op(uintptr_t k) { return k > 2 ? COMPARE_AND_WAIT64 : COMPARE_AND_WAIT; }

static void* waiter(void* which)
{
	int r;
	waiting = 1;
	if (which)
		while (word == 0 && (r = __ulock_wait(op((uintptr_t)which), &word, 0, (uintptr_t)which % 2 ? 0 : 60000000)) < 0 && errno == EINTR)
			eintr++;
	else
		while ((r = sem_wait(sem)) < 0 && errno == EINTR)
			eintr++;
	ended = 1;
	return NULL;
}

int main(void)
{
	static const char* const names[] = { "sem_wait", "__ulock_wait", "__ulock_wait, 60 s", "__ulock_wait, 64 bits", "__ulock_wait, 64 bits, 60 s" };
	int bad = 0;
	char name[32];
	snprintf(name, sizeof(name), "/ws%d", getpid());
	sem = sem_open(name, O_CREAT | O_EXCL, 0600, 0);
	if (sem == SEM_FAILED)
		return perror("sem_open"), 1;
	sem_unlink(name);
	for (uintptr_t k = 0; k < 5; k++)
	{
		pthread_t t;
		int early, failed = 0;
		word = 0, waiting = ended = eintr = 0;
		pthread_create(&t, NULL, waiter, (void*)k);
		while (!waiting)
			usleep(100);
		usleep(20000);
		thread_act_t port = pthread_mach_thread_np(t);
		for (int i = 0; i < ROUNDS; i++)
		{
			failed += thread_suspend(port) != KERN_SUCCESS;
			failed += thread_resume(port) != KERN_SUCCESS;
			usleep(200);
		}
		early = ended;
		if (k)
			word = 1, __ulock_wake(op(k), &word, 0);
		else
			sem_post(sem);
		pthread_join(t, NULL);
		const int ok = !early && !eintr && !failed;
		printf("%s %s: %d EINTR in %d suspends%s%s\n", ok ? "ok " : "BAD", names[k], eintr, ROUNDS, early ? ", ended early" : "", failed ? ", suspend failed" : "");
		bad += !ok;
	}
	return bad;
}
