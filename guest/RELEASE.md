What runs inside the machine, built by `.github/workflows/guest.yml` from unmodified upstream sources.

- `linux.gz`: Linux kernel image (GPL-2.0-only)
- `initramfs.gz`: BusyBox (GPL-2.0-only) linked with musl (MIT) and the two example programs of this repository (MIT)
- `elf.tar.xz`: the same binaries with their debugging information
- `riscv-tests.tar.xz`: the official ISA tests (BSD-3-Clause)
- `linux-*.tar.xz`, `busybox-*.tar.bz2`, `musl-*.tar.gz`, `guest-build.tar.gz`: the complete corresponding source, with the configurations and the script that turns it into the files above
- `BUILDINFO`, `SHA256SUMS`: versions, compilers and digests
