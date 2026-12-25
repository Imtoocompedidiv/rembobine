# Third-party software

The emulator, the page and the example programs are original work under the MIT licence (see `LICENSE`). The page also delivers the following.

| What | Version | Licence | Where it is used |
| --- | --- | --- | --- |
| Linux | 6.18.70 | GPL-2.0-only, with the syscall note | the kernel that boots, `web/guest/linux.gz` |
| BusyBox | 1.37.0 | GPL-2.0-only | shell and commands, in `web/guest/initramfs.gz` |
| musl | 1.2.5 | MIT | C library linked into the programs above |
| Archivo | 5.3.1 from Fontsource | SIL OFL 1.1 | interface typeface, `web/fonts/` |
| Commit Mono | 5.3.1 from Fontsource | SIL OFL 1.1 | terminal typeface, `web/fonts/` |

The tests also use the official [riscv-tests](https://github.com/riscv-software-src/riscv-tests) at commit `d11abcf4`, under the BSD 3-Clause licence. The page does not include them.

## Corresponding source

Linux and BusyBox are distributed under the GNU General Public License, version 2. They are compiled from the upstream archives without any patch. The [release `guest-1`](https://github.com/Imtoocompedidiv/rembobine/releases/tag/guest-1), which holds the binaries, also holds the complete corresponding source beside them:

- `linux-6.18.70.tar.xz`, `busybox-1.37.0.tar.bz2` and `musl-1.2.5.tar.gz`, as published upstream;
- `guest-build.tar.gz`, with the two configurations, the files of the initramfs and the script that builds everything.

`guest/versions.env` records where each archive comes from and its SHA-256 digest. The symbol file `web/guest/symbols.gz` is derived from the debugging information of the same binaries.
