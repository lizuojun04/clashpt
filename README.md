# ClashPT PC

ClashPT PC 是 Linux 个人电脑上的 Mihomo 代理管理工具。多份订阅可以同时运行，各自使用独立端口、节点选择、规则和缓存。每个端口同时支持 HTTP 和 SOCKS5，监听在 `127.0.0.1`，同一台电脑上的其他用户也可以免密使用。

例如，浏览器可以使用 `127.0.0.1:7890`，另一个应用同时使用 `127.0.0.1:7891`。[查看多订阅用法](#同时运行多个订阅)

## 安装 pc-v0.2.0

此发行包适用于 Linux x86_64。包内含 ClashPT、Mihomo v1.19.20、Bash/Zsh 集成，以及 GeoIP MMDB、GeoIP DAT、GeoSite 和 ASN 数据库。安装和本地地理规则校验均可离线完成。[下载 pc-v0.2.0](https://github.com/lizuojun04/clashpt/releases/tag/pc-v0.2.0)

**从旧版升级时，请先用旧版执行 `clashpt stop`**，然后安装新版。新版按配置分别管理进程。安装后用 `clashpt status` 核对各配置的端口，端口重复时先用 `clashpt profile port 名称 新端口` 调整，再启动。安装脚本会保留已有的 `clashpt.yaml`。

选择以下一种方式下载压缩包和校验文件。

**直接从 GitHub 下载**

```sh
release=https://github.com/lizuojun04/clashpt/releases/download/pc-v0.2.0
pkg=clashpt-pc-v0.2.0-linux-x86_64-offline.tar.gz
curl -fL --retry 3 --connect-timeout 60 -O "$release/$pkg" &&
  curl -fL --retry 3 --connect-timeout 60 -O "$release/SHA256SUMS"
```

**国内网络通过网关加速下载**

直连 GitHub 较慢时，可以通过 `gh-proxy.org` 下载同一版本的两个文件。`--noproxy '*'` 让 curl 直连网关，即使终端里设置了本地代理也能使用。

```sh
GH_PROXY=https://gh-proxy.org
release=https://github.com/lizuojun04/clashpt/releases/download/pc-v0.2.0
pkg=clashpt-pc-v0.2.0-linux-x86_64-offline.tar.gz
curl --noproxy '*' -fL --progress-bar --retry 3 --connect-timeout 60 -o "$pkg" "$GH_PROXY/$release/$pkg" &&
  curl --noproxy '*' -fL --progress-bar --retry 3 --connect-timeout 60 -o SHA256SUMS "$GH_PROXY/$release/SHA256SUMS"
```

**校验并安装**

如果目标电脑网络较慢，可通过 `scp` 将这两个文件传到目标电脑的同一目录。在该目录校验、解压并安装：

```sh
sha256sum -c SHA256SUMS &&
  tar -xzf clashpt-pc-v0.2.0-linux-x86_64-offline.tar.gz &&
  sh clashpt-pc-v0.2.0-linux-x86_64-offline/install.sh
```

默认安装到 `~/.local/bin`。按所用 Shell 选择以下两行，加入启动文件并在当前终端执行一次。

**Zsh**（`~/.zshrc`）

```zsh
export PATH="$HOME/.local/bin:$PATH"
source "$HOME/.local/share/clashpt/shell/clashpt.zsh"
```

Zsh 集成会同时启用 Tab 补全。输入 `clashpt profile ` 后按 Tab 可列出配置操作。如果只需补全，可在 `~/.zshrc` 中单独加载。

```zsh
source <(clashpt --completion zsh)
```

**Bash**（`~/.bashrc`）

```bash
export PATH="$HOME/.local/bin:$PATH"
source "$HOME/.local/share/clashpt/shell/clashpt.bash"
```

## 卸载

从解压目录的上一级执行：

```sh
sh clashpt-pc-v0.2.0-linux-x86_64-offline/uninstall.sh
```

输入 `y` 删除 ClashPT 和 Mihomo，输入 `c` 保留 Mihomo，直接回车取消。两种卸载方式都会清除 ClashPT 保存的订阅、配置、数据库及 Shell 集成文件。卸载后，从 Shell 启动文件中移除加载 `clashpt.bash` 或 `clashpt.zsh` 的那一行。自定义安装前缀时，给卸载脚本传入相同的 `--prefix DIR`。

## 快速开始

导入一份完整的 Clash/Mihomo YAML，启动后查看实际监听端口。

```sh
clashpt profile import ./config.yaml
clashpt start
clashpt status
clashpt tui
```

## 同时运行多个订阅

普通用户模式下，每份配置独立运行一个 Mihomo 实例。下面用链接导入 A，用本地文件导入 B。第一条命令等待输入订阅链接，粘贴后按回车。两种导入方式都支持 `--name` 和 `--port`。

```sh
clashpt profile subscribe --name A --port 7890
clashpt profile import ./config.yaml --name B --port 7891
clashpt start --all
clashpt status
```

```text
  Profile  Status     Proxy            Source
 A         running  127.0.0.1:7890   subscription
  B         running  127.0.0.1:7891   file
```

| 操作 | 命令 |
| --- | --- |
| 查看全部配置和运行状态 | `clashpt status` 或 `clashpt profile list` |
| 查看 B 的代理地址和控制接口 | `clashpt status B` |
| 单独启动或停止 B | `clashpt start B`、`clashpt stop B` |
| 全部启动或停止 | `clashpt start --all`、`clashpt stop --all` |
| 查询或修改 B 的端口 | `clashpt profile port B`、`clashpt profile port B 7892` |
| 打开 B 的终端界面 | `clashpt tui B` |
| 查看 B 的节点 | `clashpt nodes list --profile B` |
| 为 B 选择节点 | `clashpt nodes select '组名' '节点名' --profile B` |
| 选择省略名称时操作的配置 | `clashpt profile use B` |

第一份保存的配置成为 CLI 的当前选择。以后可用 `profile use` 修改。选择配置只决定省略名称时操作哪个实例，所有已启动实例都可以继续接收连接。

**端口分配**。首次导入时优先使用 `--port`，否则读取 YAML 中的非零 `mixed-port`，缺省为 `7890`。首次导入时如果配置给出的端口冲突，ClashPT 会自动寻找空闲端口并保存。手动指定的端口须在 `1–65535` 之间，且未被其他配置或本机程序占用。已停止的配置也保留端口。

**修改端口**。命令行和 TUI 设置的端口会在重新导入和订阅更新后保留。修改运行中实例的端口会重启该实例，现有连接可能中断。其他实例继续运行。改端口使用已保存的配置，无需重新请求订阅链接。

**脚本输出**。`clashpt status --json` 和 `clashpt profile list --json` 返回配置数组，`active` 表示 CLI 当前选择，`running` 表示运行状态，`mixed_port` 是监听端口。要读取单个实例的 `proxy`、`controller` 和 `running`，请使用 `clashpt status B --json`。

## 浏览器和终端代理

Firefox 等应用可以手动设置 HTTP 或 SOCKS5 代理。主机填 `127.0.0.1`，端口取自 `clashpt status`，用户名和密码留空。修改端口后，请同步调整应用里手动填写的端口。

加载 Bash/Zsh 集成后，可以为每个终端单独选择代理。以下示例让当前终端使用 A，单独一条命令使用 B。

```sh
clashpt proxy on A
clashpt run B -- curl https://example.com
clashpt proxy off
```

`clashpt run` 需要目标实例已经启动，适用于读取 HTTP、HTTPS 或 ALL_PROXY 环境变量的程序。未加载 Shell 集成时，可用 `eval "$(clashpt proxy on A --shell)"` 设置当前终端，使用 `eval "$(clashpt proxy off --shell)"` 清除。

加载 Shell 集成后，直接执行 `clashpt start` 会为当前终端启用所选配置。带名称的 `start A` 和 `start --all` 只启动实例。当前终端已通过 Shell 集成启用代理时，在该终端修改对应端口或退出 TUI 后会同步代理变量。其他已打开的终端可重新执行 `clashpt proxy on A`。

## TUI 操作

按 `6` 进入 Profiles。青色 `` 表示当前窗口正在查看的配置，背景高亮表示光标位置。`Status` 列的绿色 ` running` 和红色 ` stopped` 分别表示运行和停止。可以同时打开 `clashpt tui A` 和 `clashpt tui B`，两个窗口各自选择查看对象。

| 按键 | 操作 |
| --- | --- |
| `1`–`6` | 切换 Overview、Proxies、Rules、Conns、Logs、Profiles |
| `↑`、`↓` | 移动光标 |
| `Enter` | 在 Profiles 中查看选中的实例，在 Proxies 中进入策略组或选择节点 |
| `p` | 在 Profiles 中输入新端口，按 `Enter` 应用或 `Esc` 取消 |
| `s` | 在 Profiles 中启动或停止光标所在的实例 |
| `x`、`Delete` | 在 Profiles 中删除配置，按 `y` 确认 |
| `Tab`、左右方向键 | 在 Proxies 的策略组和节点列表之间切换焦点 |
| `d`、`g`、`t` | 在 Proxies 中测试当前节点、当前策略组或所有节点的延迟 |
| `End` | 在 Logs 中回到最新日志 |
| `r` | 刷新当前页面 |
| `?` | 打开快捷键帮助 |
| `q`、`Esc` | 关闭弹窗或退出界面 |

TUI 默认打开 Proxies，绿色 `` 标出组内选中的节点。Overview 展示所查看实例的实时上下行速率、流量和连接数。切换查看对象只影响当前 TUI 窗口，CLI 的选择和终端代理仍由各自的命令控制。

## TUI 配置

默认从 `~/.config/clashpt/clashpt.yaml` 读取应用设置。如果设置了绝对路径 `XDG_CONFIG_HOME`，则读取 `$XDG_CONFIG_HOME/clashpt/clashpt.yaml`。修改 `theme` 后重新打开 TUI 即可生效。颜色支持 `cyan` 等终端颜色名、带引号的十六进制颜色（例如 `"#2b3a52"`）和带引号的 ANSI 色号（例如 `"42"`）。缺少文件或省略字段时会使用[内置默认配置](src/default_clashpt.yaml)。可以保存一份 YAML 在默认路径下，按需覆盖设置。

可以指定其他配置文件：

```bash
clashpt tui --config /path/to/clashpt.yaml
```

CLI 与 TUI 共用下列图标和颜色。升级后若旧配置仍显示实心圆，可将以下字段合并到已有的 `indicators` 和 `theme` 段。图标需要支持这些字符的字体，例如 Nerd Font，也可以改成 ASCII 字符。

```yaml
indicators:
  active_profile: ""
  active_node: ""
  running: ""
  stopped: ""
theme:
  active_profile_indicator: "#20c9bd"
  active_node_indicator: "#3dceac"
  running_indicator: "#3dceac"
  stopped_indicator: red
```

`clashpt status --config /path/to/clashpt.yaml` 可指定状态输出的主题配置。

同一文件的 `latency_test.concurrency` 控制批量测延迟的并行数，填正整数，默认 `12`。系统模式的实际并行数取该值和已部署的 `system.gateway_workers` 中的较小值。修改后重新打开 TUI。测速完成提示会在 3 秒后消失，节点旁的延迟结果仍可查看。

## 更新、导出和删除配置

**修改本地 YAML 后需要重新导入。** 如果 B 来自本地文件，执行 `clashpt profile import ./config.yaml --name B`。省略名称时，ClashPT 会尝试复用相同文件路径或订阅链接的配置。多份配置共用一个来源时，请显式指定名称。

**订阅更新会一起更新节点、策略组和规则。** 可重复使用的链接可以执行 `clashpt profile update A`。一次性链接需要从服务商获取新链接，再运行 `clashpt profile subscribe --name A` 并粘贴。更新运行中的订阅会重启对应实例，更新失败时保留原配置。

`clashpt profile export B` 输出导入时的原始 YAML。单独设置的本地端口保存在 ClashPT 中，用 `clashpt profile port B` 查看。执行 `clashpt profile delete B` 会停止 B 并删除它保存的配置和缓存。

## 导入后的配置文件位置

普通用户模式默认把文件放在 `~/.config/clashpt/`。如果设置了绝对路径 `XDG_CONFIG_HOME`，则用 `$XDG_CONFIG_HOME/clashpt/`。可以用 `CLASHPT_DATA_DIR` 或 `--data-dir` 覆盖，命令行参数优先。

| 状态目录下的路径 | 内容 |
| --- | --- |
| `profile.json` | 保存全部配置的元数据和当前选择，每份配置的 `generation` 指向自己的配置目录 |
| `profile-<随机后缀>/source.yaml` | 本次导入的原始 YAML 副本，传给 `import` 的文件保留在原位置 |
| `profile-<随机后缀>/config.yaml` | Mihomo 实际使用的运行配置，包含 ClashPT 设置的本地代理端口和控制 socket |
| `core/profile-<随机后缀>/` | 每个实例的独立工作目录，包含缓存、地理数据库、进程记录 `process.json` 和日志 `mihomo.log` |
| `validate.log` | 配置校验日志 |

每次成功导入或更新会生成新的配置目录。要获取当前原始配置，可以用 `clashpt profile export`。

如果希望把状态放在仓库的 `data` 目录，先在当前终端设置环境变量，再运行导入、启动等命令。

```bash
export CLASHPT_DATA_DIR="$PWD/data/clashpt"
clashpt profile import ./config.yaml
clashpt start
```

## 系统模式（sudo + TUN）

系统模式管理一个 TUN 实例。多订阅并行使用上面的普通用户模式。系统模式需要运行中的 systemd 和 `/dev/net/tun`。由管理员先从可信来源将 clashpt 和 mihomo 安装到 root 拥有且普通用户不可写的 /usr/local/bin。首次部署和升级均使用这两个绝对路径。

```bash
sudo /usr/local/bin/clashpt --mihomo /usr/local/bin/mihomo system apply ./config.yaml
clashpt --system status
clashpt --system tui
```

可以在 `~/.config/clashpt/clashpt.yaml` 中设置 `system.gateway_workers`（默认 `8`），再由管理员应用。把同一文件中的 `latency_test.concurrency` 调到所需的测速并行数，重新打开 TUI。

```bash
sudo /usr/local/bin/clashpt --mihomo /usr/local/bin/mihomo \
  system apply ./config.yaml --settings "$HOME/.config/clashpt/clashpt.yaml"
```

`system apply` 将运行配置保存到 `/etc/clashpt/config.yaml`，并启动系统服务。默认授权调用 sudo 的用户通过 CLI 或 TUI 管理节点。系统服务的启停使用 `clashpt --system start` 和 `clashpt --system stop`，服务日志可用 `sudo journalctl -u clashpt.service` 查看。

管理员可以执行 `sudo /usr/local/bin/clashpt system remove` 卸载已登记的系统部署。

系统模式通过管理员应用配置。要使用普通模式中保存的一份配置，先按名称导出 YAML，再以管理员身份应用。

```bash
(umask 077; clashpt profile export A > ./subscription.yaml)
sudo /usr/local/bin/clashpt --mihomo /usr/local/bin/mihomo system apply ./subscription.yaml
```


