/*
 * ledger: a shop keeps four accounts, renames one of them, trades for a while
 * and closes its books. The total should never change. It does.
 *
 * The bug is real C, one line long, and is left for you to find: run the
 * program, click the wrong balance, and ask the debugger who wrote it last.
 */
#include <stdio.h>
#include <string.h>

struct account {
	char name[12];
	int balance;
};

struct account accounts[4] = {
	{ "Ada", 1000 },
	{ "Grace", 640 },
	{ "Linus", 256 },
	{ "Margaret", 512 },
};

static unsigned journal;

static void rename_account(struct account *a, const char *name)
{
	char *to = a->name;

	while ((*to++ = *name++) != '\0')
		;
}

static void transfer(struct account *from, struct account *to, int amount)
{
	from->balance -= amount;
	to->balance += amount;
	journal = journal * 31 + (unsigned)amount;
}

static void trade(void)
{
	/* Accounts 1 to 3 trade among themselves all day. */
	for (int i = 0; i < 60000; i++)
		transfer(&accounts[1 + i % 3], &accounts[1 + (i + 1) % 3], i % 7);
}

static int total(void)
{
	int sum = 0;

	for (int i = 0; i < 4; i++)
		sum += accounts[i].balance;
	return sum;
}

static void print_books(const char *title)
{
	printf("%s\n", title);
	for (int i = 0; i < 4; i++)
		printf("  %-14s %5d\n", accounts[i].name, accounts[i].balance);
	printf("  %-14s %5d\n", "total", total());
}

int main(void)
{
	int opening = total();

	print_books("Morning");
	rename_account(&accounts[0], "Ada Lovelace");
	trade();
	print_books("Evening");
	if (total() != opening)
		printf("%d missing. Nobody touched Ada's account.\n",
		       opening - total());
	return total() != opening;
}
