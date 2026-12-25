/*
 * guess: the program picks a number and gives you one try.
 *
 * The machine is deterministic, so the number is already drawn when the
 * question appears. Lose, go back to before your answer, and type again.
 */
#include <stdio.h>
#include <stdlib.h>
#include <sys/random.h>

static int pick(void)
{
	unsigned seed;

	if (getrandom(&seed, sizeof seed, 0) != sizeof seed) {
		perror("getrandom");
		exit(1);
	}
	return 1 + (int)(seed % 100);
}

int main(void)
{
	char line[32];
	int secret = pick();

	printf("I have picked a number from 1 to 100.\n");
	printf("You get one guess: ");
	fflush(stdout);
	if (!fgets(line, sizeof line, stdin))
		return 1;

	int guess = atoi(line);

	if (guess == secret) {
		printf("%d. Correct, on the first try.\n", secret);
		return 0;
	}
	printf("No, it was %d.\n", secret);
	return 1;
}
