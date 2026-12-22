# Build environment for an LGPL libmpv-2.dll (x86_64 or ARM64 Windows), cross-compiled
# on Arch Linux with shinchiro/mpv-winbuild-cmake and zhongfly/mpv-winbuild's
# LGPL patch. See build.sh.
FROM ghcr.io/archlinux/archlinux:base-devel
RUN printf '\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n' >> /etc/pacman.conf \
 && pacman -Syu --noconfirm --needed git ninja cmake meson clang lld libc++ unzip \
      ragel yasm nasm gperf rst2pdf lib32-gcc-libs lib32-glib2 python-cairo curl wget \
      mimalloc ccache python-pip 7zip shaderc \
 && pacman -Scc --noconfirm
RUN useradd -m builder && echo "builder ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/builder
USER builder
RUN git config --global user.email builder@localhost \
 && git config --global user.name builder
WORKDIR /work
