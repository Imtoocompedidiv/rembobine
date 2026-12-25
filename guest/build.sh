#!/usr/bin/env bash
# Builds everything that runs inside the machine: Linux, musl, BusyBox, the two
# example programs, and the riscv-tests used to check the processor.
#
#   guest/build.sh            all stages, results in guest/out
#   guest/build.sh kernel     one stage (fetch toolchain musl busybox programs
#                             initramfs kernel tests collect)
#
# Written for Ubuntu 24.04; see .github/workflows/guest.yml for the packages.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=${WORK:-$here/work}
out=${OUT:-$here/out}
jobs=$(nproc)

# shellcheck source=versions.env
source "$here/versions.env"
export SOURCE_DATE_EPOCH
export LC_ALL=C TZ=UTC

sysroot=$work/sysroot
cc=$work/bin/rv-musl-gcc
linux=$work/linux-$LINUX_VERSION
busybox=$work/busybox-$BUSYBOX_VERSION
musl=$work/musl-$MUSL_VERSION

arch_flags="-march=rv64imac_zicsr_zifencei -mabi=lp64"
# Frame pointers everywhere: the debugger walks them from the console driver
# down to main().
debug_flags="-g -gdwarf-5 -fno-omit-frame-pointer -fno-optimize-sibling-calls"
map_flags="-ffile-prefix-map=$work/=/"

fetch_one() {
	local url=$1 sum=$2 file=$work/dl/${1##*/}
	[ -f "$file" ] || curl -fsSL --retry 5 -o "$file" "$url"
	echo "$sum  $file" | sha256sum -c -
}

stage_fetch() {
	mkdir -p "$work/dl"
	fetch_one "$LINUX_URL" "$LINUX_SHA256"
	fetch_one "$BUSYBOX_URL" "$BUSYBOX_SHA256"
	fetch_one "$MUSL_URL" "$MUSL_SHA256"
	rm -rf "$linux" "$busybox" "$musl"
	for f in "$LINUX_URL" "$BUSYBOX_URL" "$MUSL_URL"; do
		tar -C "$work" -xf "$work/dl/${f##*/}"
	done
	rm -rf "$work/riscv-tests"
	git init -q "$work/riscv-tests"
	git -C "$work/riscv-tests" fetch -q --depth 1 "$RISCV_TESTS_URL" "$RISCV_TESTS_COMMIT"
	git -C "$work/riscv-tests" checkout -q FETCH_HEAD
	git -C "$work/riscv-tests" submodule update -q --init --depth 1 env
}

# Ubuntu's riscv64-linux-gnu-gcc has no soft-float libgcc, and its bare-metal
# sibling does. This wrapper compiles with the former against musl and links
# with the latter's libgcc.
stage_toolchain() {
	mkdir -p "$work/bin" "$sysroot"
	local libgcc gccinc
	libgcc=$(riscv64-unknown-elf-gcc -march=rv64imac -mabi=lp64 -print-libgcc-file-name)
	gccinc=$(riscv64-linux-gnu-gcc -print-file-name=include)
	cat > "$cc" <<-EOF
	#!/bin/sh
	link=1
	for arg; do
		case \$arg in -c|-S|-E|-M|-MM|-r|-Wl,-r|-nostdlib) link=0 ;; esac
	done
	flags="$arch_flags -nostdinc -isystem $sysroot/include -isystem $gccinc"
	if [ \$link = 0 ]; then
		exec riscv64-linux-gnu-gcc \$flags "\$@"
	fi
	exec riscv64-linux-gnu-gcc \$flags -static -no-pie -nostdlib -Wl,--build-id=none \\
		$sysroot/lib/crt1.o $sysroot/lib/crti.o "\$@" \\
		-Wl,--start-group $sysroot/lib/libc.a $libgcc -Wl,--end-group \\
		$sysroot/lib/crtn.o
	EOF
	chmod +x "$cc"
	for tool in ar as ld nm objcopy objdump ranlib readelf strip; do
		ln -sf "$(command -v riscv64-linux-gnu-$tool)" "$work/bin/rv-musl-$tool"
	done
}

stage_musl() {
	cd "$musl"
	./configure --target=riscv64 --prefix="$sysroot" --disable-shared --disable-wrapper \
		CC=riscv64-linux-gnu-gcc CROSS_COMPILE=riscv64-linux-gnu- \
		CFLAGS="$arch_flags -O2 $debug_flags $map_flags" \
		LIBCC="$(riscv64-unknown-elf-gcc -march=rv64imac -mabi=lp64 -print-libgcc-file-name)"
	grep -q '^SUBARCH = .*-sf' config.mak || { echo "musl did not select soft float"; exit 1; }
	make -j"$jobs"
	make install
	make -C "$linux" ARCH=riscv CROSS_COMPILE=riscv64-linux-gnu- \
		INSTALL_HDR_PATH="$sysroot" headers_install
}

stage_busybox() {
	cd "$busybox"
	make mrproper >/dev/null
	make allnoconfig >/dev/null
	sed -n 's/^\(CONFIG_[A-Z0-9_]*\)=.*/\1/p' "$here/busybox.config" > wanted
	grep -vwFf wanted .config > kept
	cat kept "$here/busybox.config" > .config
	yes '' | make oldconfig >/dev/null || true
	check_config "$here/busybox.config" .config
	make -j"$jobs" CROSS_COMPILE="$work/bin/rv-musl-" CONFIG_EXTRA_CFLAGS="$debug_flags $map_flags" \
		SKIP_STRIP=n busybox busybox.links
}

stage_programs() {
	mkdir -p "$work/programs"
	# Each program gets its own load address, so that an address alone is
	# enough to tell which program it belongs to.
	local base=0x1000000 name
	for name in ledger guess; do
		(cd "$here/programs" && "$cc" -O1 -fno-inline -g -gdwarf-5 -fno-omit-frame-pointer \
			-fno-optimize-sibling-calls -Wall -Wextra -Werror \
			"-ffile-prefix-map=$here/programs/=/usr/src/" -fdebug-prefix-map="$here/programs=/usr/src" \
			-Wl,-Ttext-segment=$base \
			-o "$work/programs/$name" "$name.c")
		riscv64-linux-gnu-strip -o "$work/programs/$name.stripped" "$work/programs/$name"
		base=$(printf '0x%x' $((base + 0x1000000)))
	done
}

stage_initramfs() {
	local list=$work/initramfs.list dir link
	gcc -O2 -o "$work/bin/gen_init_cpio" "$linux/usr/gen_init_cpio.c"
	{
		for dir in /bin /sbin /usr /usr/bin /usr/sbin /usr/local /usr/local/bin /usr/src \
			/dev /etc /proc /root /sys /tmp; do
			echo "dir $dir 0755 0 0"
		done
		echo "nod /dev/console 0600 0 0 c 5 1"
		echo "file /bin/busybox $busybox/busybox 0755 0 0"
		echo "slink /init /bin/busybox 0777 0 0"
		while read -r link; do
			[ "$link" = /bin/busybox ] || echo "slink $link /bin/busybox 0777 0 0"
		done < "$busybox/busybox.links"
		for name in ledger guess; do
			echo "file /usr/local/bin/$name $work/programs/$name.stripped 0755 0 0"
			echo "file /usr/src/$name.c $here/programs/$name.c 0644 0 0"
		done
		for file in inittab profile motd passwd group; do
			echo "file /etc/$file $here/rootfs/etc/$file 0644 0 0"
		done
		echo "file /etc/rc $here/rootfs/etc/rc 0755 0 0"
	} > "$list"
	"$work/bin/gen_init_cpio" -t "$SOURCE_DATE_EPOCH" "$list" > "$work/initramfs.cpio"
}

stage_kernel() {
	cd "$linux"
	export ARCH=riscv CROSS_COMPILE=riscv64-linux-gnu-
	KBUILD_BUILD_TIMESTAMP=$(date -u -d "@$SOURCE_DATE_EPOCH")
	export KBUILD_BUILD_TIMESTAMP KBUILD_BUILD_USER=rembobine KBUILD_BUILD_HOST=github
	make tinyconfig >/dev/null
	scripts/kconfig/merge_config.sh -m .config "$here/linux.config" >/dev/null
	make olddefconfig >/dev/null
	check_config "$here/linux.config" .config
	make -j"$jobs" Image vmlinux
}

# A dropped option is a silent change of machine: refuse it.
check_config() {
	local wanted=$1 got=$2 line failed=0
	while read -r line; do
		case $line in
		CONFIG_*) grep -qxF "$line" "$got" || { echo "not honoured: $line"; failed=1; } ;;
		'# CONFIG_'*) ! grep -q "^${line:2:-11}=" "$got" || { echo "not honoured: $line"; failed=1; } ;;
		esac
	done < "$wanted"
	return $failed
}

stage_tests() {
	cd "$work/riscv-tests/isa"
	# Only the extensions this machine has. `rv64ui` and friends hold a -p-
	# (physical) and a -v- (Sv39, user mode) variant of each test.
	# The compiler comes without a C library; the virtual memory environment
	# only wants the declarations of string.h.
	local suite options="-static -mcmodel=medany -fvisibility=hidden -nostdlib -nostartfiles"
	for suite in rv64ui rv64um rv64ua rv64uc rv64si rv64mi; do
		make -j"$jobs" XLEN=64 RISCV_PREFIX=riscv64-unknown-elf- \
			RISCV_GCC_OPTS="$options -isystem $work/sysroot/include" "$suite" >/dev/null
	done
}

stage_collect() {
	rm -rf "$out"
	mkdir -p "$out/riscv-tests" "$out/elf"
	gzip -9nc "$linux/arch/riscv/boot/Image" > "$out/linux.gz"
	gzip -9nc "$work/initramfs.cpio" > "$out/initramfs.gz"
	cp "$linux/.config" "$out/linux.config"
	cp "$busybox/.config" "$out/busybox.config"

	cp "$linux/vmlinux" "$out/elf/linux"
	cp "$busybox/busybox_unstripped" "$out/elf/busybox"
	cp "$work/programs/ledger" "$work/programs/guess" "$out/elf/"
	tar -C "$out" -cJf "$out/elf.tar.xz" --sort=name --owner=0 --group=0 --mtime="@$SOURCE_DATE_EPOCH" elf

	find "$work/riscv-tests/isa" -maxdepth 1 -type f -name 'rv64*-[pv]-*' ! -name '*.dump' \
		-exec cp {} "$out/riscv-tests/" \;
	cp "$work/riscv-tests/LICENSE" "$out/riscv-tests/"
	echo "$RISCV_TESTS_COMMIT" > "$out/riscv-tests/COMMIT"
	tar -C "$out" -cJf "$out/riscv-tests.tar.xz" --sort=name --owner=0 --group=0 --mtime="@$SOURCE_DATE_EPOCH" riscv-tests

	{
		echo "Linux $LINUX_VERSION  $LINUX_SHA256"
		echo "BusyBox $BUSYBOX_VERSION  $BUSYBOX_SHA256"
		echo "musl $MUSL_VERSION  $MUSL_SHA256"
		echo "riscv-tests $RISCV_TESTS_COMMIT"
		riscv64-linux-gnu-gcc --version | head -1
		riscv64-linux-gnu-ld --version | head -1
		riscv64-unknown-elf-gcc --version | head -1
	} > "$out/BUILDINFO"

	# The corresponding source, for the GPL parts and for anyone who wants to
	# rebuild: pristine tarballs, configurations and this script.
	cp "$work/dl/${LINUX_URL##*/}" "$work/dl/${BUSYBOX_URL##*/}" "$work/dl/${MUSL_URL##*/}" "$out/"
	tar -C "$here" -czf "$out/guest-build.tar.gz" --sort=name --owner=0 --group=0 --mtime="@$SOURCE_DATE_EPOCH" \
		build.sh versions.env linux.config busybox.config programs rootfs
	rm -rf "$out/elf" "$out/riscv-tests"
	(cd "$out" && sha256sum -- * > SHA256SUMS && cat SHA256SUMS && ls -l)
}

mkdir -p "$work"
if [ $# = 0 ]; then
	set -- fetch toolchain musl tests busybox programs initramfs kernel collect
fi
for stage; do
	echo "== $stage"
	(set -e; "stage_$stage")
done
