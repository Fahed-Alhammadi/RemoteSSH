# A throwaway Linux desktop for screenshots of the released RemoteSSH: the .deb from GitHub Releases, a virtual
# X display, WebKitWebDriver to drive the app, and the demo servers (OpenSSH as "demo", pyftpdlib with TLS as
# "files.demo"). Sample data only. Built and run by scripts/linux-screenshots.sh on the Linux test VM.
FROM ubuntu:24.04
ARG VERSION
ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl xvfb webkit2gtk-driver dbus-x11 openssh-server openssl python3 python3-pil \
      python3-pyftpdlib python3-openssl fonts-ubuntu fonts-dejavu-core sudo \
 && curl -fsSL -o /tmp/app.deb "https://github.com/Fahed-Alhammadi/RemoteSSH/releases/download/v${VERSION}/RemoteSSH_${VERSION}_amd64.deb" \
 && apt-get install -y --no-install-recommends /tmp/app.deb && rm /tmp/app.deb && rm -rf /var/lib/apt/lists/* \
 && useradd -m -s /bin/bash alex && echo 'alex:demo' | chpasswd \
 && mkdir -p /run/sshd && ssh-keygen -A
COPY e2e/ /e2e/
CMD ["/e2e/linux/run.sh"]
