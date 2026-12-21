# LU Web Agent — Kali MCP container
# Base pinned by digest (pulled & recorded 2026-12-20 WIB from your-server):
#   kalilinux/kali-rolling:latest
#   sha256:a79b63a1439fb97f56f1029996d85769660f739127ea1137e7f633b95aed9b93
FROM kalilinux/kali-rolling@sha256:a79b63a1439fb97f56f1029996d85769660f739127ea1137e7f633b95aed9b93

ENV DEBIAN_FRONTEND=noninteractive \
    TZ=Asia/Jakarta

# mcp-kali-server (Kali package of Wh0am123/MCP-Kali-Server):
#   /usr/bin/kali-server-mcp  Flask API server (default 127.0.0.1:5000, no auth)
#   /usr/bin/mcp-server       stdio MCP bridge (--server http://localhost:5000)
# Tools are the package's Recommends, installed explicitly so
# --no-install-recommends does not silently drop any of them.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      mcp-kali-server \
      nmap \
      gobuster \
      dirb \
      nikto \
      sqlmap \
      metasploit-framework \
      hydra \
      john \
      wpscan \
      enum4linux \
      wordlists \
      curl \
      dnsutils \
      whois \
      iputils-ping \
      iproute2 \
      ca-certificates \
      tzdata \
      procps \
 && ln -snf /usr/share/zoneinfo/Asia/Jakarta /etc/localtime \
 && echo Asia/Jakarta > /etc/timezone \
 && if [ -f /usr/share/wordlists/rockyou.txt.gz ]; then gunzip -kf /usr/share/wordlists/rockyou.txt.gz; fi \
 && apt-get clean \
 && rm -rf /var/lib/apt/lists/*

# Kali's nmap binary carries file capabilities
# (cap_net_bind_service,cap_net_admin,cap_net_raw=eip). With cap_drop: ALL
# the kernel refuses to exec it at all ("Operation not permitted", exit
# 126) unless NET_ADMIN is also in the bounding set. Stripping the file
# caps lets it exec under cap_drop ALL; compose adds back only NET_RAW,
# which nmap's default -sV scan needs for its raw SYN socket (proven:
# without NET_RAW it dies with "Couldn't open a raw socket").
RUN setcap -r /usr/lib/nmap/nmap

WORKDIR /work
EXPOSE 5000

# API binds 0.0.0.0 inside the container only so Docker's published port can
# reach it; compose publishes it as 127.0.0.1:5000 on the host (localhost
# only). Binding 127.0.0.1 in-container would refuse the forwarded
# connection to the container IP. The API has no auth — never publish wider.
CMD ["kali-server-mcp", "--ip", "0.0.0.0", "--port", "5000"]
