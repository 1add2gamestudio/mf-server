# mf-server 部署说明（单地域节点）

> 状态：模板已写好，**未在本机用 docker 或 systemd 实际部署**（本机没有 docker）。本地多进程集成测试见 `tests/integration/run.sh`。

## 1. 端口

| 进程 | 端口 | 说明 |
|---|---|---|
| hbbs | `HBBS_PORT`（默认 21116，TCP+UDP） | 注册与打洞 |
| hbbs | `HBBS_PORT-1`（21115） | NAT 测试与控制台（仅本机回环） |
| hbbs | `HBBS_PORT+2`（21118） | WebSocket |
| hbbr | `HBBR_PORT`（默认 21117） | 中继 |
| hbbr | `HBBR_PORT+2`（21119） | WebSocket |
| hbbs | `METRICS_PORT`，默认 **29115** | `/healthz`、`/metrics` |
| hbbr | `METRICS_PORT`，默认 **29117** | `/healthz`、`/metrics` |

- 指标端口与 21115–21119 不冲突。
- 指标接口默认只监听 **`127.0.0.1`**（`METRICS_BIND`）。`METRICS_PORT=0` 可关闭。端口被占用时只打日志，不会让服务退出。
- 要从其他机器抓取指标，请用 SSH 隧道或本机 Prometheus 抓取，**不要把 `METRICS_BIND` 设为公网地址**。
- `TRUSTED_PROXIES` 默认为空。只有放在 TLS 反向代理后面的 WebSocket 端口才需要设置，且只填代理的 IP 或 CIDR。

```sh
curl -s http://127.0.0.1:29115/healthz      # ok
curl -s http://127.0.0.1:29117/metrics | head
```

## 2. 密钥（必须）

- **hbbr 没有密钥时拒绝启动**（`KEY` 为空即退出，并打印原因）。
- hbbs 首次启动（`-k -`）会生成密钥对，公钥写入工作目录的 `id_ed25519.pub`。
- `hbbs.env` 的 `KEY` 填**私钥**，`hbbr.env` 的 `KEY` 填**公钥**（与 hbbs 的公钥一致）。
- 密钥文件和 `*.env` 不进 Git。仓库里只有 `*.example` 占位文件。

## 3. 地域选路

- hbbs 加 `--relay-regions <file>`（环境变量 `RELAY_REGIONS`）后，按 GeoIP 表选中继。
- 配置示例：`config/relay-regions.example.toml`。`relay.addr` 必须与 hbbs 的 `RELAY_SERVERS` 完全一致。
- 大陆客户端按规则走香港（hk）。新加坡（sg）是**待定**占位，不能当作已有节点。
- GeoIP 数据库（DB-IP Lite，CC BY 4.0）：

```sh
scripts/fetch-geoip.sh config      # 生成 config/dbip-country-lite.mmdb（已在 .gitignore）
```

  - 署名：`IP Geolocation by DB-IP`，链接 https://db-ip.com。许可证与署名见 `NOTICE`。
  - 数据库文件必须放在服务器上，不要入库。

## 4. 部署（Docker，示例）

```sh
cd deploy
cp hbbs.env.example hbbs.env && cp hbbr.env.example hbbr.env   # 填入真实密钥与域名
cp ../config/relay-regions.example.toml relay-regions.toml        # 改成真实中继地址
docker compose up -d --build
```

- 使用 host 网络，端口由 env 文件决定。
- 镜像在 `deploy/Dockerfile` 中从源码构建。

## 5. 部署（systemd，示例）

```sh
sudo install -m 0755 hbbs hbbr /opt/mf-server/bin/
sudo useradd -r -s /usr/sbin/nologin mfserver
sudo install -d -o mfserver /var/lib/mf-server/hbbs /var/lib/mf-server/hbbr /etc/mf-server
sudo install -m 0600 hbbs.env /etc/mf-server/hbbs.env
sudo install -m 0600 hbbr.env /etc/mf-server/hbbr.env
sudo install -m 0644 relay-regions.toml /etc/mf-server/relay-regions.toml
sudo cp systemd/mf-*.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now mf-hbbr mf-hbbs
```

- hbbr 单元设置 `MemoryMax=1G`、`CPUQuota=200%`（示例值，按主机调整）。hbbs 设置 `MemoryMax=512M`。

## 6. 备份

- 需要备份：hbbs 工作目录中的私钥文件（`id_ed25519`）、`db_v2.sqlite3`（公钥与 uuid 记录）、`relay-regions.toml`、两个 `*.env`。
- 备份前先停服务，或使用 `sqlite3 db_v2.sqlite3 ".backup '/path/bak.sqlite3'"`。

```sh
sudo systemctl stop mf-hbbs
sudo tar -C /var/lib/mf-server/hbbs -czf /root/mf-hbbs-$(date +%F).tgz .
sudo systemctl start mf-hbbs
```

## 7. 回滚

1. 保留上一版二进制：部署新版本前复制 `/opt/mf-server/bin/hbbs` 为 `hbbs.prev`，`hbbr` 同理。
2. 回滚：`sudo systemctl stop mf-hbbs mf-hbbr`，把 `.prev` 复制回原名，`systemctl start`。
3. 如果密钥被换过，hbbr 的 `KEY` 也要回到旧公钥，否则客户端连不上。
4. 回滚后检查：`curl -s 127.0.0.1:29115/healthz` 与 `127.0.0.1:29117/healthz`。

## 8. 未验证项

- Docker 镜像和 compose 未实际构建。
- systemd 单元未在真机上启动。
- 真实客户端的端到端连接和跨地域的实测延迟，需要在 M0 部署测试中完成。
