# mf-server（满分AI远程控制 server）

mf-server is the server side of ManfenDesk (满分AI远程控制). It provides
the two services a ManfenDesk client needs to find and reach another
device:

- **hbbs**: the ID/rendezvous server. Devices register with it, and it
  helps two peers find each other and connect directly when the network
  allows, or through a relay otherwise.
- **hbbr**: the relay server. It forwards traffic when a direct
  connection is not possible.

It is a modified version of
[RustDesk Server](https://github.com/rustdesk/rustdesk-server), developed
by 1add2 APP Studio (一加二工作室). It is **not** the RustDesk project and
is not affiliated with or endorsed by it.

> [!NOTE]
> Status: work in progress. The deployment templates in `deploy/` have
> not yet been run on a real server; see the "未验证项" (unverified items)
> section of `deploy/README.md`.

## Contents

- [Differences from upstream](#differences-from-upstream)
- [License and attribution](#license-and-attribution)
- [许可证与归属](#许可证与归属)
- [Build](#build)
- [Deploy and run](#deploy-and-run)
- [Disclaimer](#disclaimer)

## Differences from upstream

- Relay selection by region: when hbbs is started with
  `--relay-regions <file>` (environment variable `RELAY_REGIONS`), it
  picks a relay near the client's IP address using a GeoIP country
  database (see [NOTICE](NOTICE), section 5, for the data source and its
  license).
- hbbr refuses to start when no key is configured (`-k` or `KEY`).
- `hbbs` and `hbbr` expose `/healthz` and Prometheus `/metrics` on
  `127.0.0.1` (ports 29115 and 29117 by default; disabled with
  `METRICS_PORT=0`).
- Forwarded-client-IP headers (`X-Forwarded-For`, `X-Real-IP`) are
  trusted only from the addresses in `TRUSTED_PROXIES`.
- A multi-process integration test that runs hbbs and three hbbr
  instances locally without Docker: `tests/integration/run.sh`.
- Deployment templates for one region node in `deploy/`.

## License and attribution

mf-server is a modified version of
[RustDesk Server](https://github.com/rustdesk/rustdesk-server), developed
by 1add2 APP Studio. It is not affiliated with or endorsed by the
RustDesk project.

This program is licensed under the GNU Affero General Public License,
either version 3 or (at your option) any later version, as stated in
upstream's `debian/copyright`. See [LICENSE](LICENSE) for the full text
and [NOTICE](NOTICE) for attribution, trademarks and third-party data.

This program is distributed in the hope that it will be useful, but
WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.

### Source code

The complete corresponding source code, including our modifications, is
available at https://github.com/1add2gamestudio/mf-server . Every binary
we release is built from a tag or commit in that repository, and the
release notes name it. Because this is network server software, if you
modify it and let users interact with it over a network, the AGPL
requires you to offer those users the source of your modified version.

### Trademarks

"RustDesk" and its logo are trademarks of their owners and are not
licensed under the AGPL. This project does not use them in its
distributed form.

## 许可证与归属

满分AI远程控制服务端（mf-server）由一加二工作室（1add2 APP Studio）基于
[RustDesk Server](https://github.com/rustdesk/rustdesk-server) 修改而来，
与 RustDesk 项目没有隶属或背书关系。

本程序按上游 `debian/copyright` 所声明的 GNU Affero 通用公共许可证第 3 版或
（由你选择）任何更高版本（AGPL-3.0）授权，全文见 [LICENSE](LICENSE)，
归属、商标与第三方数据见 [NOTICE](NOTICE)。

### 源码获取

包含我们全部修改的完整对应源码公开在
https://github.com/1add2gamestudio/mf-server 。我们发布的每个二进制文件都由该
仓库的某个标签或提交构建，发布说明里写明对应的标签或提交。这是网络服务软件：
如果你修改了它并让他人通过网络使用，AGPL 要求你同样向他们提供修改后的源码。

### 商标

"RustDesk" 名称与图标属其权利人，不在 AGPL 授权范围内，本项目对外分发的版本
不使用它们。

## Build

```sh
git clone --recursive https://github.com/1add2gamestudio/mf-server
cd mf-server
cargo build --release --bins
```

`libs/hbb_common` is a git submodule, hence `--recursive` (or run
`git submodule update --init --recursive` after cloning). The binaries are
written to `target/release/`: `hbbs` and `hbbr`. (`rustdesk-utils`, the
command-line helper inherited from upstream, is also built; its name is
kept from upstream.)

If you use the GeoIP-based relay selection, download the database on the
server (it is not stored in git):

```sh
scripts/fetch-geoip.sh config     # writes config/dbip-country-lite.mmdb
```

## Deploy and run

The deployment instructions are in [`deploy/README.md`](deploy/README.md)
(ports, keys, the region-routing configuration, a Docker Compose example
and a systemd example, backup and rollback). Please follow that document;
it is the one kept in step with the templates in `deploy/`.

The essentials:

- **Keys are mandatory.** hbbs generates a key pair on first start and
  writes the public key to `id_ed25519.pub`; hbbr must be given that
  public key (`-k` or `KEY`) and exits without it.
- Key files and `*.env` files are never committed. The repository only
  contains `*.env.example` placeholders.
- `hbbs` and `hbbr` can be configured with command-line flags,
  environment variables or a config file; run `hbbs --help` or
  `hbbr --help` for the flags. The variable reference in
  [`docs/environment-variables.md`](docs/environment-variables.md) is
  inherited from upstream and still describes the base options.

The matching client is at https://github.com/1add2gamestudio/mf-desk .

## Disclaimer

This software is licensed under the GNU Affero General Public License and
comes WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See [LICENSE](LICENSE).

No trademark search has been carried out for the names "mf-server" and
"满分AI远程控制".
