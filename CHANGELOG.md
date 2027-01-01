# Changelog

All notable changes are listed here. The project follows [Semantic Versioning](https://semver.org).

## [56.0.0] - 2027-01-01

What failed, and what changed, is said: by whom, where, and since when.

### Added

- **A failure that happened is a finding** (`obs.failed`): writes refused for good and never made good, reads never answered, while the program went
  on. It names the line, since when, and whether it came back. A lost lock race or a look for what need not be there is none.
- **A production log says who changed, and since when**: requests to one folder that got slower, size for size (`obs.slower`), failures, throttling and
  uploads left open, each with its service, its folder and its moment. Two logs side by side say who stopped, began, fails or slowed (`since.change.senders`).
- The latency chart draws the folder that slowed, and marks from when until when.
- The accuracy figures have two new sets: twenty programs that swallow failures and twelve days of production logs.

### Changed

- **Breaking: `check` fails on a write or read that failed for good**, and one more of them makes a run worse. [What moves in the JSON](docs/contract.md).
- **Breaking: reading again is three things**: needless, a look for a change, or one copy a process. Only the first is told to read once; a saving
  counts what is left when each process keeps its own copy, for a minute where the program lives longer.
- **Breaking: a log or trace of several services has no limit, critical path or time to save**: no one program's time is in it. Requests and money stay.
- A run with failed requests never reads just *no finding*, and no advice speeds up what failed.
- A log's charts and moments go by its own clock (UTC), and what its whole seconds cannot tell is not drawn.
- Newer AWS SDKs for Go, Java and JavaScript, boto3 and numpy in what sonde is checked with.

### Fixed

- Of an imported log: an upload carried over from the log before no longer stretches its span and halves its cost a month; `check` holds no waiting that `show`
  says is unknown; a role's sessions are one caller, by its name.
- In the app, a log source's imports have their History, where two days are compared; a rate under one a second is said a minute or an hour, not `0.0/s`.
- The built-in store writes the day of `Last-Modified` in two digits, as HTTP asks: on the first nine days of a month the AWS SDK for Rust refused its answers, so Daft and Icechunk failed on it.
- A table's superseded log files (SlateDB's manifests) are no longer said to have been missed (`obs.neverread`).
- The chart of body sizes no longer writes its counts and sizes over each other, and a table of figures on a shared page no longer cuts them (`141 …`).
- A log no longer advises packing small objects that are read one at a time, as they are asked for.

### 中文

哪里失败了、哪里变了，都说出来：是谁、在哪、从什么时候开始。

- 新增**真实发生的失败成为发现**（`obs.failed`）：程序继续往下走，但写入被彻底拒绝且没有补上，或读取始终没有得到回答。会指出是哪一行、从何时起、后来是否恢复。抢锁失败、查看本来就可以不存在的对象，都不算。
- 新增**线上日志说清谁变了、从何时起**：某个文件夹的同等大小请求变慢（`obs.slower`）、失败、限流、没有完成的上传，都写明服务、文件夹和时间。两份日志并排比较时，说明谁停了、谁新来、谁在失败、谁变慢（`since.change.senders`）。
- 新增：延迟图画出变慢的那个文件夹，并标出起止时间。
- 新增：准确率页面多了两组评测：二十个吞掉失败的程序，十二天的线上日志。
- **不兼容变更：写入或读取彻底失败时 `check` 不通过**，多一个这样的失败，这次运行就算变差。[JSON 的变化](docs/contract.md)。
- **不兼容变更：重复读取分成三种**：不必要的、在等变化的、每个进程各读一份的。只有第一种建议只读一次；可节省的量按每个进程保留自己的一份来算，长时间运行的程序每份保留一分钟。
- **不兼容变更：来自多个服务的日志或追踪，不再给出瓶颈、关键路径和可节省的时间**，因为那不是任何一个程序的时间。请求数和费用照常给出。
- 变更：有请求失败时，不会只说「没有发现」，也不会建议给失败的请求提速。
- 变更：日志的图表和时间按日志自己的时钟（UTC）显示；整秒时间推不出来的内容不再画。
- 变更：检查 sonde 所用的 Go、Java、JavaScript 版 AWS SDK，以及 boto3、numpy 更新到新版本。
- 修复导入日志的数字：上一份日志带过来的上传不再拉长时间跨度、把每月费用算成一半；`show` 说不知道的等待时间，`check` 不再拿来判断；同一角色的多个会话算作一个调用方，并显示角色名。
- 修复：应用里，同一日志来源的多次导入有了「历史」页，可以比较两天；每秒不到一次的速率按每分钟或每小时显示，不再是 `0.0/秒`。
- 修复：内置存储的 `Last-Modified` 日期改为 HTTP 要求的两位数。此前每月 1–9 日，AWS SDK for Rust 会拒收它的应答，Daft 和 Icechunk 因此失败。
- 修复：表自己的日志文件被新版本取代后没人读（如 SlateDB 的清单），不再说成漏读（`obs.neverread`）。
- 修复：正文大小图的数字和刻度不再重叠；分享页表格里的数字不再被截断（`141 …`）。
- 修复：日志里按需逐个读取的小对象，不再建议合并。

## [55.0.0] - 2026-12-31

Software others wrote, told right: whose request it was, what it was for, and what you can do about it.

### Added

- **What restic, kopia, Litestream, ClickHouse, DVC and MLflow do is said in their own words**: a backup, a cleanup, a sync, a push, in place
  of hundreds of requests with no name.
- JSON: those six as `format`, and `(not named: <client>)` for a sender sonde cannot name.
- For contributors: ten jobs of ready-made software join those recorded each night and held on every change.

### Changed

- **Breaking: of ready-made software, advice is only what its user can do.** Its own setting where there is one (Litestream's `sync-interval`,
  ClickHouse's `async_insert`); the rest is a plain fact, with no code to change and in no saving. [What moves in the JSON](docs/contract.md).
- **Breaking: no saving comes from time in which nothing was asked of the store**, before a run's first request and after its last.
- On macOS, menus, tips and the palette show the system's glass (from macOS 26) or a lighter blur before it; side panels are solid.
- Newer AWS SDKs, pyarrow and tokio in what sonde is checked with and builds on.

### Fixed

- **A trial said *broke* of programs that had lost nothing**: those that name what they write by chance or by its content (restic, ClickHouse,
  DVC) are read by what they left, and *unclear* is said where that cannot be told.
- **A request could be put to a line of another program.** The uploads of a tool that a script started were said to be the script's.
- A file its only writer read before writing it again was said to be made by two at once.

### 中文

把别人写好的软件说对：请求是谁发的、为了什么、你能做什么。

- 新增**用软件自己的说法说明 restic、kopia、Litestream、ClickHouse、DVC 和 MLflow 做了什么**：一次备份、一次清理、一次同步、一次推送，不再是几百条没有名字的请求。
- 新增 JSON：`format` 可以是上面六种；说不出发送者时写作 `(not named: <客户端>)`。
- 面向贡献者：十个现成软件的作业加入每晚录制，并在每次改动时核对。
- **不兼容变更：对现成的软件，只给使用者做得到的建议。** 它自己有设置就说设置（Litestream 的 `sync-interval`、ClickHouse 的 `async_insert`）；其余只陈述事实，不要求改代码，也不计入可节省的量。[JSON 的变化](docs/contract.md)。
- **不兼容变更：没有向存储发请求的时间不再算进可节省的量**，即第一个请求之前和最后一个请求之后的时间。
- 变更：macOS 上的菜单、提示和命令面板使用系统的玻璃材质（macOS 26 起），更早的系统用更轻的模糊；侧边面板改为不透明。
- 变更：更新了用于构建和检验的 AWS SDK、pyarrow 和 tokio。
- 修复：**没有丢数据的程序被试验判为「出错」。** restic、ClickHouse、DVC 这类按随机数或内容给文件取名的程序，现在按最终留下的内容判断；判断不了的说「无法判断」。
- 修复：**请求可能被记到另一个程序的代码行上。** 脚本启动的工具所做的上传，曾被说成是脚本自己发的。
- 修复：唯一的写者先读再重写同一个文件，曾被说成两方同时创建。

## [54.0.0] - 2026-12-31

Table formats, told right: what is committed, whether several writers are safe, and who can make a change.

### Added

- **Of each table, whether several writers are safe**, in one sentence: its commits are held by a condition, a lock or the catalog, or by nothing,
  and then one writer at a time is.
- **Each finding says who can make its change**: your code, a setting of the engine, the table or the bucket, or no one but the library.
- **The picture of the order of publishing has a row for each table**: every version's files, how long they waited for their commit, the commit, and
  those that went with nothing to hold them. Also `show --by publish`.
- **Lance's branches, tags and blobs, Icechunk's commits and DuckLake's files** are read as what they are.
- JSON: `mend`, `why.publishing.tables`, the premise `oneWriter`, and the formats `Icechunk` and `DuckLake`.

### Changed

- **Breaking: what an engine does inside itself is said without advice**, and is in no saving. Jobs of Hudi, Spark and others were told to change what
  only their makers can. [What moves in the JSON](docs/contract.md).
- **Breaking: a table's own files are no longer each a thing the run rests on.** Their names are theirs alone; what matters is said once, of
  the table.
- For contributors: twenty jobs of today's engines (Iceberg v3 and Hudi on Spark, Paimon, Delta, Lance, Daft, Ray and others) are recorded
  each night and held to what is true of them, and a recording of each is held on every change.
- Small updates of what sonde builds on.

### Fixed

- **Files committed later in the run were said to be in no version.** A job that writes its files and commits them seconds after, as large ones
  do, was told that it had left them behind.
- pyiceberg was told of an option of pyarrow it has no way to pass on, and clients that are not Hadoop's of a setting of s3a.

### 中文

把表格式说对：哪些文件已提交、多个写者同时写是否安全、该由谁来改。

- 新增**每张表用一句话说明多个写者是否安全**：提交由条件写、锁或目录服务（catalog）保护；或者没有任何保护，那就同一时间只能有一个写者。
- 新增**每个问题都说明该由谁来改**：你的代码，引擎、表或桶的设置，还是只有库的作者能改。
- 新增**「发布顺序」图里每张表一行**：每个版本的文件、文件等待提交的时间、提交本身，以及没有任何保护的提交。`show --by publish` 里也有。
- 新增识别 **Lance 的分支、标签和 blob，Icechunk 的提交，DuckLake 的数据文件**。
- 新增 JSON 字段：`mend`、`why.publishing.tables`，前提 `oneWriter`，格式 `Icechunk` 和 `DuckLake`。
- **不兼容变更：引擎内部的行为只作说明，不再给建议**，也不计入可节省的量。以前 Hudi、Spark 等作业会被要求修改只有引擎作者才能改的地方。[JSON 的变化](docs/contract.md)。
- **不兼容变更：表自己的文件不再逐个列为运行的前提。** 它们的名字本来就不会重复；真正要紧的，按表说一次。
- 面向贡献者：每晚录制 20 个当前版本引擎的作业（Spark 上的 Iceberg v3 和 Hudi、Paimon、Delta、Lance、Daft、Ray 等），与事实逐一核对；每次改动还会核对留存的录制。
- 变更：更新了几个小依赖。
- 修复：**运行中稍后才提交的文件，被说成不属于任何版本。** 先写文件、几秒后再提交的作业（大作业往往如此）会被误报为留下了无主文件。
- 修复：建议 pyiceberg 使用一个它无法传递的 pyarrow 选项；向不是 Hadoop 的客户端推荐 s3a 的设置。

## [53.0.0] - 2026-12-30

A latency is the store's, wherever it is said, and a large run is read in half the time.

### Added

- **A run's notification has two buttons**: Show findings, where there are any, and Run again.
- **Tables are copied as tables.** The operations copied paste as a table in a document, a mail or a ticket as well as in a spreadsheet, and
  a block of cells can be dragged over in the tables that are there to be read.
- JSON: `programMs` beside each kind and row, and `waiting.inFlightMs`: what waited for the program, and what was in flight.

### Changed

- **Breaking: latency and waiting are the store's time everywhere**: tables, percentiles, charts, `--since`, `runs`, `compare`, `check`.
  What a request waited for the program is said beside it. In 52.0 the parts of the time said so and the tables did not: over 14 ordinary
  programs, the median "latency" was 79% the program's own. [What moves in the JSON](docs/contract.md).
- **Breaking: `max-waiting` holds the waiting for the store.** A limit set before has more room now; record the baseline again.
- **A million requests are analysed in half the time**, in about the memory they took (up to 4% more): each thing is worked out once, and independent parts go at
  once. What a run says is the same, byte for byte.
- The index of the runs stays small and is read once a command. With thousands of runs written elsewhere (`-o`), a small one is
  shown in a tenth of the time.
- Native Shell 0.12.0, and small updates of what sonde builds on.

### Fixed

- **At a terminal, `run` drew its bar of the time without its colours**, and with codes in its place. Every command that draws in colour is tested in
  a real terminal now.
- Writers of one file that each read it, ask with HEAD just before they save, and save on that, were said to read it again and again, or to
  check it before a read that was another writer's.
- A Python program asleep in `asyncio.sleep` was said to wait for a thread or an event.
- With Homebrew's Python, lines of the standard library could be said as the program's own: its folder is named there by a link to it.
- For contributors: a question of the accuracy page was a near tie; it also holds that the figures of one run agree with each other. The
  macOS unit and UI tests share a runner. No test writes to your own runs.

### 中文

延迟只算存储的时间，处处一致；大型运行的分析时间减半。

- 新增**运行结束的通知带两个按钮**：「查看问题」（有发现时）和「再次运行」。
- 新增**复制出来就是表格**：复制的操作列表粘进文档、邮件、工单也是表格，粘进电子表格照旧；只读的表格可以拖选一块单元格来复制。
- 新增 JSON 字段：每个种类和每一行旁的 `programMs`，以及 `waiting.inFlightMs`，分别是等待程序的时间和请求在途的时间。
- **不兼容变更：延迟和等待在任何地方都只算存储的时间**：表格、分位数、图表、`--since`、`runs`、`compare`、`check`。请求等待程序的部分在旁边单独说明。52.0 只在时间构成里分开，表格里没有：14 个普通程序里，所谓「延迟」的中位数有 79% 其实是程序自己的时间。[JSON 的变化](docs/contract.md)。
- **不兼容变更：`max-waiting` 限制的是等待存储的时间。** 以前设的限额现在会更宽松，请重新录制基线。
- 变更：**一百万次请求的分析时间减半**，内存基本不变（最多多 4%）：每样东西只算一次，互不相干的部分同时算。得出的结论逐字节相同。
- 变更：运行索引保持小巧，每条命令只读一次。用 `-o` 在别处写过几千次运行时，查看一次小运行的时间降到原来的十分之一。
- 变更：Native Shell 升级到 0.12.0，并更新了几个小依赖。
- 修复：**在终端里，`run` 画的时间条没有颜色**，还夹着控制码。现在每条会输出颜色的命令都在真实终端里测试。
- 修复：多个写者各自读取同一文件、保存前再用 HEAD 查看版本并以此为条件写入时，会被说成反复读取同一对象，或把别的写者的读取当成「先查再读」。
- 修复：Python 程序在 `asyncio.sleep` 里睡眠时，被说成在等待线程或事件。
- 修复：使用 Homebrew 的 Python 时，标准库的代码行可能被说成程序自己的：那里报告的目录是一个符号链接。
- 面向贡献者：准确率页有一题的答案过于接近，现已拉开；并新增核对，同一次运行的各处数字必须一致。macOS 的单元测试和界面测试合用一台机器。测试不再写入你自己的运行数据。

## [52.0.0] - 2026-12-29

Every word is so: a slow program is not called a slow store, and what the recording did not see is said.

### Added

- **What a request waited for the program is told apart from the store**: for its body to come, for its answer to be taken. Where the time
  went, what limits a run, the savings, the advice on a pool and the charts all count it as the program's. A PUT whose body the program
  sent 30 ms late read as a store of 30.5 ms; it reads as 0.5 ms of the store and 30 ms of the program. JSON: `parts.programInMs`, among others.
- **Requests that went to another store are said**, with the client, its line and how to change it (Python, Node.js, and DuckDB in a Python
  program). A run that got none no longer says the program sent none (JSON: `elsewhere`).
- **`sonde review` is given the program, not a file of it**: what the code imports from its own project is followed (Python, JavaScript,
  TypeScript, Go) and `--code FOLDER` reads any language. A file there was no room for is named. In the app, choose the folder. On 18
  projects of 7 or 8 files, a strong model found 11 of 11 mistakes (9 before), a small one 19 of 22 (16).
- Each picture of a claim says what its colours are, and same-named files are told apart by folder. In the app, an agent answers in the
  app's language.

### Changed

- **Breaking**: `programMs` in the time's parts holds what requests waited for the program, and `firstByteMs` and `transferMs` no
  longer do. A recording made before 52.0 cannot tell them apart and reads as it did: compared with a new one, time seems to move from the
  store to the program. Record the older side again to compare them.
- A claim of a review is held to what the recording shows of it: writes at the same time count as one lost where they stored different things,
  a count nearly right is right, and a quoted line is found where it is.

### Fixed

- Objects that hold the same by chance (a flag, an empty file) were called copies of the one read last.
- `-o` into a folder that is not there named a hidden file of sonde's own (exit 70). It names the folder (exit 64).
- `run` said where the time went twice when it drew it, and that nothing came twice when nothing did.
- The most in flight, written over the last bars of the requests' chart, is a number on its scale.

### 中文

说出来的每一句都是真的：程序慢不再说成存储慢，录制没有看到的会明说。

- 新增**把「等程序」和「等存储」分开**：请求体迟迟没到、应答迟迟没被取走，都算程序的时间。时间去向、运行瓶颈、预计节省、连接池建议和图表都按此计算。程序晚 30 毫秒才发出请求体的 PUT，过去记成存储花了 30.5 毫秒，现在是存储 0.5 毫秒、程序 30 毫秒。JSON 增加 `parts.programInMs` 等字段。
- 新增**请求去了别的存储时明说**：指出是哪个客户端、在哪一行、怎么改（Python、Node.js，以及 Python 程序里的 DuckDB）。没有收到请求的运行，不再说程序「没有发出 S3 请求」（JSON：`elsewhere`）。
- 新增**`sonde review` 收录整个程序，而不只是一个文件**：顺着 import 找到项目自己的文件（Python、JavaScript、TypeScript、Go），`--code 文件夹` 对任何语言都有效；放不下的文件会列出名字。应用里可以直接选择代码文件夹。在 18 个七八个文件的项目上，强模型找到了 11 个错误中的 11 个（过去 9 个），小模型 22 次中找到 19 次（过去 16 次）。
- 每条结论的图都有图例；同名文件用所在文件夹区分。在应用里提问时，智能体用应用的语言回答。
- **不兼容变更**：时间构成里的 `programMs` 现在包含请求等待程序的时间，`firstByteMs` 和 `transferMs` 不再包含。52.0 之前的录制分不清这两者，读法不变；拿它和新录制对比，会像是时间从存储挪到了程序，请把旧的一方重新录制。
- 变更：核对评审结论时更看事实：同时写入、内容又不同的，算作丢失了一次写入；数量相近算对；引用的代码按它实际所在的行查找。
- 修复：内容碰巧相同的对象（标记文件、空文件）曾被说成是最近读过的那个对象的复制。
- 修复：`-o` 指向不存在的文件夹时，报错里是 sonde 自己的隐藏文件名（退出码 70），现在指出是哪个文件夹（退出码 64）。
- 修复：`run` 画出时间去向后又用文字重复一遍；没有收到请求时也说了两遍。
- 修复：请求图上「最多同时进行」的文字盖住了最后几根柱子，现在只在刻度上标数字。

## [51.1.0] - 2026-12-29

What to change comes first, silence says what it is, and a fix is shown in figures.

### Added

- **A run with no finding says so**, in the CLI and the app: its requests were checked, not whether its data is right, and `sonde review` has
  an agent judge that. Of 90 such runs in our set, 36 were of programs with a mistake.
- **`sonde review --since` shows both runs whole**: requests, bytes and time, then and now (JSON: `review.since.measured`).
- **An agent alone, beside an agent with sonde** ([figures](docs/accuracy.md#with-an-agent-sonde-review)), and what the recording adds.

### Changed

- **`show` and `run` say the findings before where the time went.** The first was at line 9; it is at line 4. Nothing is left out, and
  `-f json` is as it was: over 190 programs, the same 148 findings.

### Fixed

- A password of the program's code, printed by it with no name beside it, was masked in the code and not in the output a review is given.
- A claim that rests on a request that failed in the run is no longer *unproven* because a trial of another failure passed.
- `review --code` took a relative folder (`--code .`) and read no code in it, without a word.
- For contributors: the History test opened the run before when the new one was slow to begin (Windows, by schedule).

### 中文

先说该改什么；没有发现时说清楚查了什么；改完之后给出前后数字。

- 新增**没有发现时的说明**（命令行和应用）：只检查了请求，没有判断数据对不对，可以用 `sonde review` 让智能体判断。我们的程序集里有 90 次运行没有任何发现，其中 36 个程序其实有错。
- 新增**`sonde review --since` 给出两次运行的整体数字**：前后的请求数、字节数和时间（JSON：`review.since.measured`）。
- 新增**智能体单独评审与配合 sonde 评审的对比**（[数据](docs/accuracy.md#with-an-agent-sonde-review)），并说明录制带来了什么。
- 变更：**`show` 和 `run` 先列发现，再说时间花在哪里。** 第一条发现从第 9 行提前到第 4 行，内容一条不少，`-f json` 不变：190 个程序上仍是同样的 148 条发现。
- 修复：代码里的密码被程序直接打印出来、旁边又没有名字时，评审案卷只遮住了代码，没有遮住输出。
- 修复：结论所依据的请求在这次运行里确实失败了，就不再因为另一种故障的试验通过而判为「未证实」。
- 修复：`review --code` 给相对路径（如 `--code .`）时读不到代码，也不提示。
- 面向贡献者：新运行启动较慢时，历史页测试会误开上一次运行（Windows 定时任务）。

## [51.0.0] - 2026-12-28

A review to rely on: nothing secret goes with it, a slip does not undo it, and after the fix it says what is gone.

### Added

- **After the fix**: `sonde review NEW --since RUN` says of each claim whether it is **gone**, **still** there or **unknown**. A trial tells
  first, then this run where it shows data gone wrong as before, then the agent, where its facts hold in this run.
- **Ask an agent…** in the app: it finds the agents installed (or takes a command), shows the case whole before it is sent, says what it
  holds and lacks, and can be stopped. Each claim shows its requests as a picture; after the fix, then and now, one over the other. A
  shared page holds the review too.
- **`sonde run` keeps what the program prints**, as the app did, so an agent and whoever opens the run see it. Its secrets are masked.
  A terminal stays a terminal. `--no-output`, or `[record] output = false`, keeps none.
- `review --code FOLDER`, for a run recorded elsewhere; `--timeout SECONDS`; and before a case goes anywhere, a line of what it
  holds, what it lacks and how many values were masked.
- **Accuracy on 20 new programs, each asked three times** ([figures](docs/accuracy.md#with-an-agent-sonde-review)): a strong model found
  38 of 39 mistakes and said nothing untrue of a right program; a small one 33 of 39, with 4 untrue claims in 21. sonde alone
  found none of these thirteen: what they get wrong is what the data means.

### Changed

- **Breaking**: a run file made by `sonde run`, and a page made by `share`, now hold the program's output (`share --redact`
  leaves it out). `--no-output` keeps a run as 50.0 made it.
- **One masker** for a program's output and its code: AWS keys, private keys, tokens of the services that mark theirs, `Authorization`,
  signed URLs, passwords in URLs, and values under a name that says so. 50.0's case let some through.
  Personal data is not guessed at ([security](docs/security.md#secrets)).
- An agent is asked once more where a fact of its answer does not hold, or the answer cannot be read. One slip among four facts
  or more no longer makes a claim *unproven*. Where the facts are so and the harm is the agent's conclusion, sonde says it.
- For readers of the JSON: `review.claims[].shown`, `review.again`, `review.since`.
- thiserror 2.0.27.

### Fixed

- **Fewer untrue words of right programs**: 16 of 57 known ones got one, now 6. `obs.small` leaves out files named by an id, a table's own, and one made
  from one; `obs.rmw`, state that one writer saves; `obs.deletedinuse`, items put and taken back in a folder that goes on; `obs.serial`, a
  binary search. No mistake found before is lost.
- A damaged compressed run said "empty run file"; now that it is damaged.
- For contributors: long tests of the Time pane go to a chart by its group, as a person does; they took their whole time on macOS's runners.

### 中文

让评审信得过：不带出密钥，一处笔误不至于推翻结论，改完之后能说清哪些问题没了。

- 新增**改后复查**：`sonde review NEW --since RUN` 逐条说明上次的结论现在是**已消失**、**仍存在**还是**无法判断**。先看试验，再看这次运行里是否还有同样的数据问题，最后才听智能体的，而且它给出的事实必须在这次运行里成立。
- 应用新增**「让智能体评审…」**：自动找出本机已装的智能体（也可以填命令），发送前可以看到完整案卷，说明里面有什么、缺什么，可以随时停止。每条结论附请求图；改完之后，前后两张图上下对照。分享页也带上评审。
- **`sonde run` 会保留程序的输出**（应用原本就保留），密钥先遮蔽，终端仍是终端。用 `--no-output` 或 `[record] output = false` 关闭。
- 新增 `review --code FOLDER`（运行记录来自别处时指明代码在哪）、`--timeout SECONDS`；案卷送出前会用一行说明里面有什么、缺什么、遮蔽了多少个值。
- **用 20 个全新程序检验，每个问三遍**（[数据](docs/accuracy.md#with-an-agent-sonde-review)）：强模型 39 次找到 38 次，对正确程序没有不实的说法；小模型 39 次找到 33 次，21 次里有 4 次不实。这 13 个错误 sonde 自己一个也没找到，它们错在数据的含义上。
- 不兼容变更：`sonde run` 生成的运行文件和 `share` 生成的页面现在包含程序输出（`share --redact` 会去掉）；`--no-output` 与 50.0 一致。
- 变更：输出和代码共用**同一套遮蔽规则**，覆盖 AWS 密钥、私钥、各服务有固定格式的令牌、`Authorization`、签名 URL、URL 中的密码，以及名字表明是密钥的值；50.0 的案卷会漏掉其中一些。个人信息不做猜测（[安全](docs/security.md#secrets)）。
- 变更：事实不成立或回答读不懂时，会再问智能体一次；四条以上事实里错一条，不再判为「未证实」；事实成立而危害只是智能体的推断时，会明确说明。
- JSON 读者注意：新增 `review.claims[].shown`、`review.again`、`review.since`。
- 变更：升级 thiserror 2.0.27。
- 修复：**对正确程序的不实提示更少**，57 个已知程序里从 16 个降到 6 个，原先能找到的错误一个没丢。
- 修复：损坏的压缩运行文件会说明已损坏，不再说是空文件。

## [50.0.0] - 2026-12-28

What the rules cannot know, an agent may say, and the recording is asked whether it is so.

### Added

- **`sonde review`**: has an agent you name (`--with "claude -p"`, or any command that reads a prompt and prints an answer) look for
  mistakes no rule knows. It gets a case: the requests by number, the code that sent them, what the rules found. Each claim it makes
  has to name its requests and facts about them, and sonde checks those: **proven** by a trial or by the run itself,
  **evidence** when every fact holds, **unproven** when one does not. `--prove` runs the trials the claims name. sonde has no model
  and no key, and sends nothing over the network; what reads as a key is masked, and `--redact` hides names, code and output.
  `check` never fails for a claim.
- **Nineteen findings by what came of the requests.** Data lost while each answer was 200: a data set's files written over unread
  (`obs.partlost`), files stored empty (`obs.emptied`), late files deleted unread (`obs.sweptunread`), a log begun anew read on
  from the old one's end (`obs.offsetlost`), an upload aborted while it is sent (`obs.abortedinuse`), a mirror that removes what
  another brought (`obs.mirrored`), a write let go because the name was taken (`obs.notstored`), a name worked out that was in use
  (`obs.nameinuse`), a set deleted under its reader (`obs.deletedinuse`). Data passed over: a count that ends at the first number
  missing (`obs.stoppedatgap`), names looked for in another folder (`obs.elsewhere`), a key used as an event spells it
  (`obs.misspelt`), the last round's files taken for this one's (`obs.staleround`), results listed as inputs (`obs.ownoutput`). What a copy or a
  tag call takes away: tags (`obs.tagslost`), metadata sent and ignored (`obs.metaignored`), a storage class (`obs.classlost`), the
  time an object was made (`obs.renewed`). And a HEAD after every write (`obs.storedasked`). Each with its fix.
- **Seen, or could be**: a finding about data says whether it happened in this run or what it would need to (a second writer, a crash).
- **Lineage** (*Time › Data*, `show --by lineage`): which files each output was made of, as the run shows it.
- **A picture for each finding about data**: its objects, and what was done to them in what order, beside its fix.
- **Accuracy on 60 new programs and 10 jobs of open-source projects never seen before** ([figures](docs/accuracy.md#500s)).
  sonde alone found 8 of 45 mistakes and left 14 of 25 right ones alone: the aim (a third, three in four) is **not** met. `sonde review`
  with a strong model found 38 of 45 and left all 25 alone; with a small one, 31 and 24.
- For readers of the JSON: `findings[].seen` and `needs`; `why.lineage`; `show`'s `review`; `sonde review -f json`.

### Changed

- **Breaking**: a refused write that the program printed of is **`told`**, where 49.0 said `broke`: `run --trial` and `check` do not
  fail for it. And `check` fails on the new warnings until they are fixed.
- A million requests are read in 339 MiB, from 391; the budget is 375 (400).
- An object's history is drawn with who wrote over whom, and how long each premise had to hold with the premises: two charts fewer
  that said the same.
- tokio 1.55.1, flate2 1.2.0, syn, proc-macro2, thiserror. Native Shell stays at 0.11.1, its newest.
- For contributors: the nightly run tells a runner that never came from a check that failed, and asks once more for the first.

### Fixed

- No longer said, and was not so: another writer, of a thread that only watches; a listing in small pages, of one begun at a random name; a HEAD too
  many, of one that asks whether an object changed; copies, of the few objects that came out as they went in; small files, of
  empty ones; originals deleted early, of a probe's own rounds; a newer file deleted, by who had sent it.
- On Windows, `verifyArgv` lost a backslash of a path that begins with `\\?\`: the program was not run again.
- Arrow's directory markers were given Hadoop's advice; now Arrow's own (`create_dir=False`).

### 中文

规则判断不了的，可以请智能体来说；说得对不对，由运行记录来核对。

- 新增 **`sonde review`**：请你指定的智能体（`--with "claude -p"`，或任何能读入提示、输出回答的命令）找规则认不出的错误。它拿到一份案卷：编了号的请求、发出请求的代码、规则已有的发现。它的每条结论都要指明是哪些请求、有什么事实，sonde 逐条核对：**已证实**（试验或运行本身证明）、**有证据**（所依据的事实全部成立）、**未证实**（有一条不成立）。`--prove` 会运行结论点名的试验。sonde 不内置模型，不保存密钥，自己也不向网络发送任何内容；像密钥的内容会遮住，`--redact` 还会隐藏名字、代码和输出。`check` 不会因为这些结论而不通过。
- 新增**十九类按结果判断的发现**，每类都附改法。
  - 每个响应都是 200、数据却丢了：数据集文件没读过就被覆盖（`obs.partlost`）、文件存成空的（`obs.emptied`）、晚到的文件没读就删（`obs.sweptunread`）、日志重新开始后仍从旧末尾往下读（`obs.offsetlost`）、上传途中被中止（`obs.abortedinuse`）、同步时删掉另一个来源的文件（`obs.mirrored`）、因重名没写进去也没处理（`obs.notstored`）、算出的新名字已被占用（`obs.nameinuse`）、读取途中整套文件被删（`obs.deletedinuse`）。
  - 数据被漏掉：按编号读到缺号就停（`obs.stoppedatgap`）、到另一个目录找名字（`obs.elsewhere`）、直接用事件里编码过的键（`obs.misspelt`）、把上一轮的文件当成这一轮的（`obs.staleround`）、把结果当成输入列出来（`obs.ownoutput`）。
  - 复制或打标签带走了原有的东西：标签（`obs.tagslost`）、发送了却被忽略的元数据（`obs.metaignored`）、存储类型（`obs.classlost`）、对象原来的时间（`obs.renewed`）。
  - 还有每次写后都多查一次是否存在（`obs.storedasked`）。
- **已经发生，还是可能发生**：关于数据的发现会说明，是这次运行里已经发生，还是要有什么条件（另一个写入者、一次崩溃）才会发生。
- 新增**数据来历图**（「时间」页「数据」组，`show --by lineage`）：从运行记录看，每个输出由哪些文件做成。
- **关于数据的每条发现都配一张图**：涉及哪些对象，先后发生了什么，就在改法旁边。
- **用 60 个全新程序和 10 个开源项目的任务检验了准确度**（[数据](docs/accuracy.md#500s)）。
  sonde 自己找到 45 个错误中的 8 个，25 个正确程序中有 14 个没有误报，**没有**达到目标（找到三分之一、四分之三不误报）。`sonde review` 配强模型找到 38 个，25 个全部没有误报；配小模型是 31 个和 24 个。
- 不兼容变更：写入被拒而程序有报告的，结论从「被破坏」改为**「已告知」**（`told`），`run --trial` 和 `check` 不会因此不通过。新增的警告修好之前，`check` 不通过。
- 变更：读取一百万个请求从 391 MiB 降到 339 MiB，上限从 400 MiB 降到 375 MiB。
- 变更：对象历史并入「谁覆盖了谁」，前提要保持多久并入「前提」，少了两张重复的图。
- 变更：升级 tokio 1.55.1、flate2 1.2.0、syn、proc-macro2、thiserror；Native Shell 0.11.1 已是最新。
- 修复了多处不实的提示：只旁观的线程不再算另一个写入者；从随机名字开始的列目录不再算分页太小；用来确认对象有没有变的 HEAD 不再算多余；多数对象都加工过时，少数原样写出的不再算复制；空对象不再算小文件；探测用的写入和删除不再算过早删除；写入者自己删掉的不再算误删新文件。
- 修复：在 Windows 上，`verifyArgv` 会把以 `\\?\` 开头的路径少写一个反斜杠，程序没能重新运行。
- 修复：Arrow 写入的目录标记给的是 Hadoop 的建议，现在给 Arrow 自己的（`create_dir=False`）。

## [49.0.0] - 2026-12-27

What a run rests on, and what came of it.

### Added

- **Premises**: what must hold for a run to be right and nothing in it makes sure of ("no one else writes `state.json` between
  its read and the write back"), each with its lines, what breaks it and how to make sure. Eight kinds. They are no
  findings: `check` does not fail on them. After the findings of `sonde run`, in `show --by premise`, and in the app.
- **Two trials that break a premise on purpose**, when named: `--trial=other-writer` (another program writes between a read and
  the write that goes by it) and `new-file` (a file comes between two listings). On the demo or a store of this machine.
- **Three findings by what came of it**, however the program went wrong: objects that came, were there to be listed and were
  never read though later ones were (`obs.neverread`); a folder's names listed again and again for one in fifty of them
  (`obs.unusednames`); most bytes downloaded twice by ranges that overlap (`obs.readagain`).
- **A run keeps what its listings named**: each object's key, time and size, up to 100,000 a run. `share --redact` hides them as
  it does other keys.
- **Four charts, in a group of their own** (*Time › Data*, with those of the bytes, the order of publishing, an object's
  history and what wrote over what): what the run rests on, how long each premise had to hold, when each file came and when it
  was read (those missed in red), and how much of what was listed and downloaded was used. In the shared page too.
- **Accuracy on twenty more programs sonde had never seen** ([figures](docs/accuracy.md#490s)): 2 of 13 mistakes found, 3 of 7
  right programs left alone, no better than 48.0. Premises were one at most a program and seven of eight true, but none
  named a mistake. The aim, half and three in four, is not met.
- For readers of the JSON: `why.premises`, `why.came`, `why.taken`; `show --by premise`, `arrival` and `listing`; a trial's
  `others`, `unasked` and `lookedAgain`.

### Changed

- `check` fails on `obs.neverread` until it is fixed: `--init` never writes it as known. The other two are warnings.
- The charts of the bytes, publishing, histories and overwrites moved from *The run* to *Data*.
- Native Shell 0.11.1.
- A state read as a program begins and saved again and again has one writer: no more a warning that another's change is lost.
- A run's own folder under an id that is all digits is its own, as any other: what a killed run leaves there is leftovers.
- For contributors: a scheduled check that is red opens an issue that names each job and step, and the next green one closes it.

### Fixed

- Files of the same content copied by several threads were counted short, and now and then not told at all (`obs.copied`): a
  read of another thread's, still on its way, hid the one that had ended. So for what a key was read to hold
  (`obs.rewritten`).

### 中文

一次运行的正确依赖什么，以及它最终造成了什么。

- 新增**前提清单**：要让这次运行正确，有哪些事必须成立、而程序自己并没有保证（例如「从读取到写回之间，没有别人写 `state.json`」），每条都给出代码行、什么情况会打破它、怎样保证。共八类。它们不是发现，`check` 不会因此不通过。显示在 `sonde run` 的发现之后、`show --by premise` 和应用里。
- 新增**两种专门打破前提的试验**，只在点名时运行：`--trial=other-writer`（在读取与据此写回之间，另一个程序先写了）和 `new-file`（两次列目录之间来了新文件）。只用于演示存储或本机上的存储。
- 新增**三类按结果判断的发现**，不管程序是怎么错的：来过、列目录时也在、却从未被读取，而更晚来的反而读了（`obs.neverread`）；一个目录反复整个列出，用到的名字不到五十分之一（`obs.unusednames`）；范围互相重叠，下载的字节大多是重复的（`obs.readagain`）。
- **运行记录会保存列目录列出了什么**：每个对象的键、时间和大小，每次运行最多 100,000 个。`share --redact` 会像其他键一样隐藏它们。
- **新增四张图，并有了自己的分组**（「时间」页的「数据」组，原有的字节去向、发布顺序、对象历史、覆盖关系也归到这里）：这次运行依赖什么；每个前提要保持多久；每个文件何时到达、何时被读（漏掉的标红）；列出和下载的内容用掉了多少。分享页里也有。
- **又用 20 个 sonde 从没见过的程序检验了准确度**（[数据](docs/accuracy.md#490s)）：13 处错误找到 2 处，7 个正确的程序有 3 个没被误报，不比 48.0 好。每个程序最多一条前提，八条里七条属实，但没有一条点中错误。原定目标（找到一半、四分之三不误报）没有达到。
- 变更：`obs.neverread` 修好之前 `check` 一直不通过：`--init` 从不把它记为已知。另外两类是警告。
- 变更：字节去向、发布顺序、对象历史与覆盖关系四张图，从「整次运行」移到「数据」组。
- 变更：升级到 Native Shell 0.11.1。
- 修复：程序启动时读一次状态、之后反复保存的，不再误报「另一个写入者的修改丢失」。
- 修复：运行自己的目录名恰好全是数字时，也认作它自己的目录：被中断的运行留在那里的只算残留。
- 修复：多个线程同时复制内容相同的文件时，`obs.copied` 会少算份数，偶尔整条漏报：别的线程还没读完的那次读取，盖掉了已读完的那次。判断键里原有内容的 `obs.rewritten` 同样修正。
- 参与开发者：定时检查变红时会自动开一条 issue，列出每个失败的任务与步骤，下一次恢复后自动关闭。

## [48.0.0] - 2026-12-26

A failure that is passed over is seen too.

### Added

- **A trial of a request refused for good** (`denied`): one request of each kind is answered 403 however often it is sent (a batch
  of deletes: 200 with `Errors`). A program that stops with an error is right; one that goes on and ends well is held to its
  clean run's data.
- **Eleven findings**, each with its fix. What passes unseen: one name by the second for several contents (`obs.clockkeys`); the
  last by name taken for the highest number (`obs.nameorder`); a key two looked for and both wrote (`obs.raced`); objects a round
  passed over (`obs.passedover`); inputs moved to done before they are read (`obs.movedfirst`). What a request says wrong: ranges
  that share a byte (`obs.overlap`); a write held to an ETag looked up after its read (`obs.laterlook`); a newer object deleted by
  its name (`obs.deletednewer`); a web site with no content types (`obs.untyped`); an object rewritten again and again that caches
  are told to keep for long (`obs.cachedlong`); tags sent apart from the object (`obs.tagged`).
- `obs.connections` is also said of the one line that makes a client for each request, where the rest of the program keeps its own.
- **Two charts**: what became of each failure (answered when sent again, given up, passed over), and what wrote over what (*Time*
  and the shared page). Where the bytes went names lines of code; an object's history says who wrote over it.
- The demo store keeps object tags.
- Accuracy on twenty more programs sonde had never seen ([figures](docs/accuracy.md#programs-it-had-never-seen)): **2 of 13 mistakes
  found**, 4 of 7 right programs left alone, as they came out the first time: short of what this release aimed at (half, and
  three in four). Seven of the missed are found since.
- For readers of the JSON: `why.aftermath`, `why.over`; a trial's `exit` and `cleanExit`, and its `standing` `leftovers`; new
  values of a finding's `kind` (the eleven above) and of a scenario's name (`denied`).

### Changed

- **`--trial` alone runs `denied` too** of a program that writes, and one that passes over a refused request `broke`: a job that
  passed with 47.0 may fail. `denied = false` under `[data]` of sonde.toml leaves it out.
- **Objects more that the program never reads itself are `leftovers`** after a trial, no longer `degraded`.
- `check` fails on each of the new findings but `obs.tagged` until it is fixed: `--init` never writes them as known.
- The app is on Native Shell 0.11: its tables draw faster, an update downloads what changed alone where it can, and a run's
  operations come back where they were left, in the order they were sorted.
- Where the bytes went names each line of code beside its bar: the note under it ("By line: …") is gone.
- A release waits for the app's tests on macOS.

### Fixed

- The demo store took `?tagging`, `?acl` and the like for the object itself: `PUT ?tagging` wrote the tags over it. What it does
  not hold is answered 501.
- The demo store said when an object was written to the millisecond; S3 says it to the second, and so does it now.
- A trial could say "never written" of an output whose name holds an id that was digits alone by chance.
- Inputs deleted one by one, each once its output is written, were told to be deleted as a batch.
- A pyarrow program was now and then shown no change for its finding, where few looks at it fell inside the library.
- The app stood still for seconds on the *Time* page of a run with many folders over many minutes: its heat map
  worked every cell out again for each cell. No chart does so now.
- In the app, what was chosen in a run (a finding with its fix, an operation) could close by itself as its program ended: now and
  then the demo's fix, just opened.

### 中文

失败被悄悄跳过，也能看见。

- 新增：请求被永久拒绝的试验（`denied`）：每一类请求挑一个，无论重发多少次都回 403（批量删除则回 200 并带 `Errors`）。报错退出的程序是对的；继续运行并正常结束的，会拿它留下的数据与正常运行比对。
- 新增十一类发现及其改法。悄悄发生的：同一秒的名字写了几份不同内容（`obs.clockkeys`）；把按名字排在最后的当成编号最大的（`obs.nameorder`）；两方都先查后写同一个键（`obs.raced`）；被一轮处理漏过的对象（`obs.passedover`）；还没读就先移到「已完成」的输入（`obs.movedfirst`）。请求本身说错的：范围首尾重叠一个字节（`obs.overlap`）；写入条件用的是读取之后才查到的 ETag（`obs.laterlook`）；按名字删掉了更新的对象（`obs.deletednewer`）；网站文件没有内容类型（`obs.untyped`）；反复改写的对象却让缓存长期保留（`obs.cachedlong`）；标签与对象分开发送（`obs.tagged`）。
- `obs.connections` 现在也会指出「每个请求新建一个客户端」的那一行，即使程序其余部分都复用客户端。
- 新增两张图：每个失败后来怎样了（重发后成功、放弃、被跳过），以及谁覆盖了谁（「时间」页与分享页）。字节去向图标出代码行；对象的历史会说明它被谁覆盖。
- 演示存储支持对象标签。
- 在另外二十个从未见过的程序上的准确率，按首次结果公布：**13 个错误只找到 2 个**，7 个正确的程序有 4 个没有被误说。没有达到本版本的目标（一半，以及四分之三）。漏掉的错误中有 7 个现在已能找到。
- 变更：单独的 `--trial` 对会写入的程序也运行 `denied`，跳过被拒请求的程序会判为「未通过」：在 47.0 上通过的任务可能会失败。在 sonde.toml 的 `[data]` 下写 `denied = false` 可以关闭。
- 变更：试验后多出来、而程序自己从不读取的对象，标为「残留」，不再标为「降级」。
- 变更：除 `obs.tagged` 外，新发现修好之前 `check` 一直不通过：`--init` 从不把它们记为已知。
- 变更：应用升级到 Native Shell 0.11：表格绘制更快，更新在可行时只下载有变化的部分，切换面板后操作列表会回到原来的位置和排序。
- 变更：字节去向图把代码行直接写在图上，图下方「按行」的注释随之去掉。
- 变更：发布前必须通过应用在 macOS 上的测试。
- 修复：演示存储曾把 `?tagging`、`?acl` 等请求当成对象本身：`PUT ?tagging` 会用标签覆盖对象。它不支持的，现在回 501。
- 修复：演示存储曾把写入时间精确到毫秒；S3 只到秒，现在与 S3 一致。
- 修复：输出名字里的 id 碰巧全是数字时，试验可能误说它「从未写出」。
- 修复：处理完一个就删除一个输入的程序，曾被建议改成批量删除。
- 修复：pyarrow 程序的发现偶尔没有给出改法（采样很少落在库内部时）。
- 修复：文件夹多、时间长的运行，应用的「时间」页会卡住好几秒：热力图每画一格都把所有格子重算一遍。现在所有图表都不会这样。
- 修复：应用里，程序结束的那一刻，在运行中选中的内容（一条发现及其改法、一个操作）可能自己关掉：演示刚打开的修复面板偶尔就会这样。

## [47.0.0] - 2026-12-25

Fewer false words, and what comes late is seen. The last with an Intel macOS build was 46.2.0.

### Removed

- **The package for Macs with an Intel processor.** `install.sh` says so there and gives the command for 46.2.0, the last with it.
  A workflow that runs the Action on an Intel macOS runner stays at `hxddh/sonde@v46`, or moves to an Apple silicon one.

### Added

- **A trial of data that comes late** (`--trial=late-object`): an object left out of the first listing of its place and there
  from then on. A program that goes on from the last key it saw never reads it.
- **Five findings**, each with its fix: objects that sort before the key a program goes on from, never read (`obs.latekeys`);
  parts left of a longer write before, read with the new ones (`obs.leftover`); a copy that drops the content type or metadata
  (`obs.metalost`); small or short-lived objects in a storage class that bills for more (`obs.coldsmall`); an object read and
  written back whole a piece at a time (`obs.piecemeal`).
- **Where its keys came from** (*Time*; `show --by origin`): for each kind of request and folder, what gave the program its keys,
  what had to wait for that, and how many could have gone at once.
- **An answer that did not reach the program is said.** Where the program hangs or is stopped and an answer had not gone out to
  it, sonde says so, rather than that the program was waiting on its own code.
- Accuracy on twenty more programs sonde had never seen ([figures](docs/accuracy.md#programs-it-had-never-seen)): 4 of 13
  mistakes found, 4 of 7 right programs left alone, as they came out the first time.
- For readers of the JSON: `why.origins`; new values of a finding's `kind` (the five above), of a limit's `why` (`unheard`), of
  `show --by` (`origin`), of a scenario's name (`late-object`).

### Changed

- `obs.small` is not said of objects that packing would not serve: with metadata of the program's own, a page's files, deleted
  again by the run, or read by a name another object gave.
- `check` fails on `obs.latekeys`, `obs.leftover` and `obs.metalost` until each is fixed: `--init` never writes them as known.
- The demo store keeps the headers an object is served with (`Cache-Control`, `Content-Encoding`, `Expires`…).
- `install.sh` in a shell under Rosetta installs the Apple silicon build.

### Fixed

- A pointer (`latest.json`) its one publisher reads for what it published last was called a lost update waiting to happen.
- A Parquet file's footer read twice by one scan, and a download split in parts sent at once, were called ranges read again.
- **A trial on the demo store began on what the clean run had left**, so a program that leaves alone what is there already was
  said to be broken: every trial, from the command line and in the app, starts where the clean run did.
- A key named in a manifest was taken for one the program had, once eight other objects had been read.
- **A program on an old boto3 (1.34) could stand still for 60 s under sonde** after it wrote an object of no bytes (`_SUCCESS`):
  the `100 Continue` it asks for was not sent, and it read the connection's next answer wrong.

### 中文

误报更少，迟到的数据也看得见。46.2.0 是最后一个带 Intel macOS 包的版本。

- 移除：不再提供 Intel 芯片 Mac 的安装包。在这样的 Mac 上，`install.sh` 会说明这一点，并给出安装 46.2.0（最后一个支持的版本）的命令。在 Intel macOS runner 上使用 Action 的工作流请留在 `hxddh/sonde@v46`，或改用 Apple 芯片的 runner。
- 新增：数据迟到的试验（`--trial=late-object`）：某个对象在所在位置的第一次列举里缺席，之后一直都在。只从「上次看到的最后一个键」往后列举的程序，永远读不到它。
- 新增五类发现及其改法：排在续读位置之前、始终没被读取的对象（`obs.latekeys`）；上一次更长的写入留下的分片，与新分片一起被读取（`obs.leftover`）；复制时丢掉了内容类型或元数据（`obs.metalost`）；小对象或很快删除的对象放进了按更大、更久计费的存储类别（`obs.coldsmall`）；一个对象每改一小块就整个读出再写回（`obs.piecemeal`）。
- 新增：它的键从哪里来（「时间」页；`show --by origin`）：每一类请求、每个文件夹的键由谁给出，哪些必须等，哪些本可以同时发出。
- 新增：没送到程序的应答会说出来。程序卡住或被终止时，如果有应答还没发到它那里，sonde 会直说，而不再说成程序在等自己的代码。
- 在另外二十个从未见过的程序上的准确率，按首次结果公布：13 个错误找到 4 个，7 个正确的程序有 4 个没有被误说。
- 打包并无帮助的小对象不再触发 `obs.small`：带有自定义元数据的、网页文件、本次运行又删除的，以及按另一个对象给出的名字读取的。
- `obs.latekeys`、`obs.leftover`、`obs.metalost` 修好之前 `check` 一直不通过：`--init` 从不把它们记为已知。
- 演示存储会保留对象的响应头（`Cache-Control`、`Content-Encoding`、`Expires` 等）。
- 在 Rosetta 终端里运行 `install.sh`，会安装 Apple 芯片版本。
- 修复：使用旧版 boto3（1.34）的程序写入空对象（`_SUCCESS`）后，在 sonde 下可能停住 60 秒：它要求的 `100 Continue` 没有发出，于是读错了同一连接上的下一个应答。
- 修复：只有一个发布者的指针（`latest.json`），发布者读取自己上次发布的内容，曾被误说成可能丢失更新。
- 修复：一次扫描把 Parquet 文件尾读了两次、一次下载拆成几段同时发出，曾被误说成重复读取。
- 修复：在演示存储上，每次试验曾接着正常运行留下的数据开始，「已存在就跳过」的程序因此被误说成坏了。现在无论命令行还是应用，每次试验都从正常运行的起点开始。
- 修复：清单里写明的键，在程序又读了八个对象之后，曾被当成程序原本就有的。

## [46.2.0] - 2026-12-25

Finds the code that gets data wrong, and proves it on the spot.

### Added

- **Seven findings** of code that gets data wrong, or moves too much of it, each with its fix: objects deleted before their
  replacement is written (`obs.deletedfirst`), a marker or pointer written before its data (`obs.earlymarker`), an object read
  in ranges while it is replaced (`obs.mixedread`), a prefix with no closing slash that takes other names' keys
  (`obs.siblings`), a listing's first page taken for all of it (`obs.firstpage`), a HEAD for what a listing had said
  (`obs.headlisted`), an object written whole each time it grows (`obs.growing`).
- **The order a run published in** (*Time*; `show --by publish`): what it wrote, marked and deleted, and the stretches in which a
  crash leaves less than there was, or a reader takes a part for the whole.
- **What its objects went through** (*Time*; `show --by history`): each version of an object written more than once, and the
  reads that saw it.
- **`--trial=crash` tries the dangerous moments first**: a kill between a delete and its replacement, or between a marker and its
  data, where the clean run shows one.
- Accuracy on twenty more programs sonde had never seen ([figures](docs/accuracy.md#programs-it-had-never-seen)): 5 of 14
  mistakes found, 2 of 6 right programs left alone, as they came out the first time.
- For readers of the JSON (a minor adds these, by the [contract](docs/contract.md)): `why.publishing`, `why.history`; new values
  of a finding's `kind` (the seven above) and of `show --by` (`publish`, `history`).

### Changed

- `crash` and `two-copies` say `unclear` less: what varies in order alone is compared in any order, what varies otherwise by its
  size, and a run after a kill that read nothing the killed one left is held to have done all of it anew.
- `check --init` never writes the first five of those findings as known: `check` fails until each is fixed.

### Fixed

- A pointer (`latest.json`) that one part of a program looks at and another writes was called read and written back, a lost
  update waiting to happen.

### 中文

找出会让数据出错的写法，并当场证明。

- 新增七类发现及其改法，针对会弄错数据、或搬运过多数据的写法：先删除、后写入替代内容（`obs.deletedfirst`）；标记或指针写在数据之前（`obs.earlymarker`）；对象在被替换的同时被分段读取（`obs.mixedread`）；前缀末尾缺少斜杠，把其他名字的键也算了进来（`obs.siblings`）；把列举的第一页当成全部（`obs.firstpage`）；列举已经给出的信息又用 HEAD 去问（`obs.headlisted`）；对象每增长一点就整个重写（`obs.growing`）。
- 新增：它按什么顺序发布（「时间」页；`show --by publish`）：写入、标记和删除的先后，以及哪些时段崩溃会丢数据，或让读取者把一部分当成全部。
- 新增：它的对象经历了什么（「时间」页；`show --by history`）：多次写入的对象的每个版本，以及哪些读取读到了它。
- `--trial=crash` 先试危险的时刻：正常运行显示出删除与替代之间、标记与数据之间有空档时，先在那里终止程序。
- `crash` 和 `two-copies` 更少回答「说不清」：只有顺序不同的内容按不计顺序比较，其他会变的内容比较大小；终止后重跑的那次如果没有读到上次留下的任何东西，就认定它全部重做了一遍。
- `check --init` 从不把前五类发现记为已知：修好之前 `check` 一直不通过。
- 修复：程序的一处查看指针（`latest.json`）、另一处写入它，曾被误说成「读后写回」、可能丢失更新。
- 在另外二十个从未见过的程序上的准确率，按首次结果公布：14 个错误找到 5 个，6 个正确的程序有 2 个没有被误说。

## [46.1.0] - 2026-12-25

What sonde tells you to change is safe to do, runs where you paste it, and misses less.

### Added

- **Four findings**, with their fixes: a listing gone through in small pages (`obs.pages`), objects copied through the program
  (`obs.copied`), the same contents written again (`obs.rewritten`), answers left before their end (`obs.unread`).
- **Where the bytes went, and of what use they were** (*Time*; `show --by data`): read once or again, copied, left; written
  new, the same as was there, replaced; by folder and line.
- **What could go at once, and what has to wait** (*Time*; `show --by order`): each loop as it was, and in the rounds it could take.
- **The time making S3 clients takes** is one of the states a Python run's whole time is made of.
- **Accuracy on programs sonde had never seen** ([figures](docs/accuracy.md#programs-it-had-never-seen)): their first
  answers, kept as they were. Of 15 mistakes chosen to be easy to miss, it found 5.
- For readers of the JSON (a minor adds these, by the [contract](docs/contract.md)): `why.data`, `why.order`; new values of a
  finding's `kind` (the four above), of a state (`client`), of a fix's `sdk` (`python-asyncio`), of `show --by` (`data`, `order`); aiobotocore
  is named as such in `sdk`, no longer as botocore.

### Fixed

- **A loop that writes the same keys again and again was told to send 8 at once**, which could leave an older write
  standing. It is told to do so a round at a time, each key once in it.
- The fix for an aiobotocore program is asyncio's, and for boto3's transfers its `TransferConfig`. A program that uses
  aiobotocore through a package (s3fs) is given no code for a client it does not have.
- A manifest read for the ETag it is then written on is no longer called read again and again.
- `run --trial` on the built-in demo store lets the program delete its own files; it was refused, and so not tried.
- An upload's parts sent one after another are found on a machine that takes long to hash each.
- Reads of what another loop wrote are no longer told to go in rounds, with code that named `rounds` and did not run.

### 中文

给出的建议可以放心照做、贴进程序就能运行，漏掉的也更少。

- 新增四类发现及其改法：以很小的分页列举（`obs.pages`）、经由程序复制对象（`obs.copied`）、重复写入相同内容（`obs.rewritten`）、没有读完就放下的应答（`obs.unread`）。
- 新增：字节去了哪里、有没有用（「时间」页；`show --by data`）：读一次、重复读、复制、没读完；新写入、与原来相同、被替换；按文件夹和代码行列出。
- 新增：哪些可以同时进行，哪些必须等待（「时间」页；`show --by order`）：每个循环原来的样子，以及可以分成的几轮。
- 新增：创建 S3 客户端所用的时间，成为 Python 运行全部时间中的一种状态。
- 新增：在 sonde 从未见过的程序上的准确度（[数据](docs/accuracy.md#programs-it-had-never-seen)）：保留第一次的回答，不再改写。15 个特意挑选、容易漏掉的错误，找到 5 个。
- JSON 的读者请注意（按[契约](docs/contract.md)属于小版本新增）：`why.data`、`why.order`；发现的 `kind`（上述四类）、状态（`client`）、改法的 `sdk`（`python-asyncio`）和 `show --by`（`data`、`order`）各有新值；`sdk` 现在如实写明 aiobotocore，不再写作 botocore。
- 修复：对反复写同一批键的循环，原先建议「同时发 8 个」，可能让较早的写入留到最后；现在建议一轮一轮地发，每轮中每个键只写一次。
- 修复：aiobotocore 程序得到的是 asyncio 的改法，boto3 传输得到的是它自己的 `TransferConfig`。经由其他包（如 s3fs）使用 aiobotocore 的程序，不再给出它用不上的代码。
- 修复：为了取得 ETag、再按该 ETag 写回而读取的清单，不再被说成反复读取。
- 修复：在内置演示存储上 `run --trial` 时，程序可以删除自己的文件；原先会被拒绝，因而无法测试。
- 修复：在计算哈希较慢的机器上，一个接一个上传的分段现在也能被发现。
- 修复：读取另一个循环写入的对象时，不再建议“分轮”发送；原先给出的代码引用了未定义的 `rounds`，无法运行。

## [46.0.0] - 2026-12-24

What was tried is said, and no more: how each upload was framed on another store, what a store refuses and how, what was left
out and why. And time is seen changing: what decided how long a run took, what sending again cost it, what it used
meanwhile, and which commit moved it.

### Changed

What breaks, and why this is a major ([contract](docs/contract.md#breaks)):

- **`replay` frames an upload as the program did** (signed chunks, a trailer), signed again with the store's key; 45.0 sent each
  whole. A store that takes no signed chunks now says so.
- **`fit` says what was tried**: "what was tried holds", with how much, and `untried` where nothing was compared. 45.0 said
  `fits` of a run none of whose requests could be sent. Exit codes are as they were.
- **`endpoints test --probes` asks 13 things more**, so a store that passed may differ.
- A saving's range (`simulated`) spans what the program's own work may take on another machine: it held 8 of 8 mended jobs,
  45.0's 2.
- The demo store checks signatures.

### Added

- **What a replay tried** (`tried`): each kind of upload framed as the program did, as recorded and as sent; and every request,
  framing, header and concurrency it did not try, with why.
- **Probes** of signed chunks and their trailer, unsigned and empty ones, a part, the smallest chunk a store takes (found and
  said, not judged); and of what S3 refuses, compared by status and code, never by the message.
- **What decided how long it took**: from the run's end back, each request the next one waited for, over the run's time
  (*Time*; `show --by critical`). A request not on that path can be made faster with no gain.
- **What sending again cost**: the time the run stood still for it, by operation and line, and each call from its first
  failure to its last answer (*Time*; `show --by retry`).
- **What it used, and when**: requests at once, bytes a second each way, processors and memory, on one time (*Time*).
- **What each run's time went to**, and the commit that changed it (*History*); `runs trend` says since which run the whole
  takes longer.
- **Where else a program runs as it is**: what it relies on beside how each store it was replayed on answered; a press says
  what the answer rests on (*History*).
- **Java**: what the program was doing with no request in flight, at which line, and the functions that led to each request.

### Fixed

- A saving at a line whose package works on a thread of its own (s3fs) counts that work each time; 45.0 did by chance, and said
  0.4 to 1.3 times what was saved.
- A saving of requests a package sends several at once (zarr, delta-rs, pyarrow) counts all their time in flight: what lay between
  one and the next was kept as the program's own, and on a busy machine half of what was saved went unsaid.

### 中文

只说测过的：上传在另一个存储上以什么分帧方式发送，存储拒绝什么、如何拒绝，哪些没有测、为什么。时间的变化也看得清：是什么决定了一次运行用多久，重新发送花了多少代价，期间用了什么资源，哪个提交改变了它。

- 变更（不兼容，[契约](docs/contract.md#breaks)）：`replay` 按程序原来的方式分帧上传（签名分块、尾部校验），并用该存储的密钥重新签名；45.0 一律整体发送。不接受签名分块的存储现在会如实报出。
- 变更：`fit` 只说测过的部分：「测过的都成立」，并说明测了多少；没有任何可比较的应答时为 `untried`。45.0 对一个请求都没能发出的运行也说 `fits`。退出码不变。
- 变更：`endpoints test --probes` 多测 13 项，原先全部通过的存储可能出现不同。
- 变更：预计节省的范围（`simulated`）计入程序自身工作在不同机器上的差异：八个改好的作业全部落在范围内，45.0 只有两个。演示存储会校验签名。
- 新增：重放测了什么（`tried`）：每类上传在程序、录制和重放时各是什么分帧；没有测的请求、分帧、请求头和并发，逐项说明原因。
- 新增：探测签名分块及其尾部、未签名与空分块、分段上传、存储能接受的最小分块（只报告，不据此判定）；以及 S3 会拒绝的请求，按状态码和错误码比较，从不比较提示文字。
- 新增：是什么决定了它用多久：从运行结束往回推，每个请求都是下一个请求在等的那个（「时间」页；`show --by critical`）。不在这条路径上的请求变快，没有收益。
- 新增：重新发送的代价：运行为此停了多久，按操作和代码行列出；每个调用从第一次失败到最终应答（「时间」页；`show --by retry`）。
- 新增：用了什么资源、在什么时候：同时进行的请求、每秒收发字节、处理器和内存，共用一条时间轴（「时间」页）。
- 新增：每次运行的时间花在哪里，以及哪个提交改变了它（「历史」页）；`runs trend` 会说明整次运行从哪一次起变长。
- 新增：程序还能在哪些存储上照样运行：它依赖的行为，对照每个重放过的存储如何应答；按一下即可看到依据（「历史」页）。
- 新增：Java：没有请求时程序在做什么、在哪一行，以及通向每个请求的函数。
- 修复：在自己的线程里干活的库（s3fs），其工作现在每次都计入预计节省的时间；45.0 时有时无，报出的数是实际节省的 0.4 到 1.3 倍。
- 修复：库同时发出多个请求时（zarr、delta-rs、pyarrow），预计节省的时间现在计入它们在途的全部时间；以前把请求之间的间隔都算作程序自己的工作，机器忙时会少报一半。

## [45.0.0] - 2026-12-24

Where a run's time went, all of it, from its start to its exit: what the program did, which function each request was for,
what each of its processes did, where it is stuck, and which step the change moved. And the time a change is said to save is
near the time it saves.

### Changed

What breaks, and why this is a major ([contract](docs/contract.md#breaks)):

- **A saving in time counts the program's own work beside the requests it saves** (`savesMs`; `workMs` of it): larger than
  44.0's. On eight jobs of data tools mended as told, 44.0 said a tenth to a half of what was saved; 45.0 says 0.6 to 1.4 times it, by the machine.
- `why.own.computingMs` of a Python or Node.js program is what it was seen doing, no longer its CPU.

Also:

- *Time* opens on five charts, in the order one asks: where the time went, the run over time, what sent the requests, which step moved, what the
  changes would save. Press a part, a function, a process or a problem, and the others show what is its. Every other chart is
  under them, for a closer look.
- `sonde run` prints the run as a bar.

### Added

- **The whole time, named**: starting, loading, computing, waiting for the store, a thread, a process or the network, sleeping, exiting, each at
  its lines (`show --by state`). What cannot be told is said so.
- **What sent the requests**: every function of yours that led to one, with its time, requests, bytes and cost, a shared
  helper's under each of its callers (`show --by path`).
- **Each process** of a program of several, over one time.
- **Where it is stuck**: ten seconds with nothing done, and `run` says at which line, waiting for what. `--live` says all along what it is at.
- **Two runs, step by step**: each operation, and each part of the program's own time, faster, slower, new or gone.
- **Node.js**: what computed or loaded, at which line, and the functions that led to each request.
- **`run -e demo --latency 25`**: the demo store answers as late as S3 does, so its times mean something. What a run is said to take there
  has two figures where its requests go at once.
- [Accuracy](docs/accuracy.md#of-a-program-that-knows) is held of all of this, on every change to sonde.

### Fixed

- An object asked for with HEAD twice and then read (s3fs's `exists`, then `cat`) saves both, not one.
- A million requests take no more memory for it all: what a replay holds is let go first.
- The app says one length of a run, start to exit, in its head and against the run before it.
- The app's list counted what the program was doing as requests, of a run in progress or imported (44.0).

### 中文

一次运行的时间去了哪里，从启动到退出全部说清：程序当时在做什么，每个请求为哪个函数而发，每个进程在做什么，卡在哪里，改动让哪一步变快。预计能省的时间，也接近真正省下的时间。

- 变更（不兼容，[契约](docs/contract.md#breaks)）：预计节省的时间（`savesMs`）计入随请求一起省去的程序自身工作（其中 `workMs`），数值比 44.0 大；在八个按建议改好的数据工具作业上，44.0
  只报出实际节省的一成到一半，45.0 为 0.6 到 1.4 倍（因机器而异）。Python 与 Node.js 程序的 `why.own.computingMs` 按实际所见计算，不再取 CPU 时间。
- 变更：「时间」页先展示五张图：时间去哪了、运行全景、请求是谁触发的、哪一步变了、改动能省多少；点其中一段、一个函数、一个进程或一个问题，其余图显示对应部分。原有图表都保留在其后的「深入查看」。`sonde run`
  也会打印这条时间条。
- 新增：整段时间都有名目：启动、加载、计算、等待存储、等待线程或进程、网络、休眠、退出，并附代码行（`show --by state`）；说不清的如实说明。
- 新增：请求是谁触发的：通向每个请求的各层函数，及其时间、请求数、字节与费用；共用函数的请求分别记在各调用者名下（`show --by path`）。
- 新增：多进程程序，每个进程一行，共用一条时间轴。
- 新增：十秒毫无进展时，`run` 会说明停在哪一行、在等什么；`--live` 全程显示当前状态。
- 新增：两次运行逐步对照：每个操作、程序自身的每一部分，变快、变慢、新增或消失。
- 新增：Node.js：在哪一行计算或加载，以及通向每个请求的函数。
- 新增：`run -e demo --latency 25`：演示存储按 S3 的延迟应答，得到的时间才有意义；并发请求的推算给出两个数。
- 新增：以上都纳入[准确率](docs/accuracy.md#of-a-program-that-knows)检验，每次改动都运行。
- 修复：读取之前连发两次 HEAD 的对象（s3fs 的 `exists` 再 `cat`），两次都算作可省，以前只算一次。
- 修复：应用里一次运行的时长只有一个说法（从启动到退出），标题与前后对比一致。
- 修复：应用列表把程序状态的记录也算成请求（进行中或导入的运行，44.0）。

## [44.0.0] - 2026-12-23

See what your software does to S3, all of it: which line, for which commit or read, and what the program did between
its requests. What sonde finds is now named in the words of the tool that caused it, with a change that was tried.

### Changed

What breaks, and why this is a major ([contract](docs/contract.md#breaks)):

- **Run files are format 3**: 43.0 and older cannot read one of 44.0; 44.0 reads both.
- **A trial that cannot tell says `unclear`**: contents that differ from run to run were not compared, and read
  `survived`; a table's commit more, `degraded`. Neither was known.
- **A finding gone because the run did other work is `gone`**, not `fixed`.
- **New findings** (`obs.commits`, `obs.relog`; `obs.small` of small uploads of one part too) may need a place in `[check.findings]`.

Also:

- The README and the app open on what sonde is for, once more: what your software does to S3. Trials come after.

### Added

- **One timeline** (*Time*; the shared page too): the program's lines, its operations and its requests over each other. Press one, and the rest
  shows what is its.
- **The program's own time, opened**: computing or waiting, how much memory, and at which lines (Python).
- **What one operation takes**: requests of one commit, one read of a table, one upload; how much of it is the table's
  log and metadata, how much was read before; whether each takes more than the last, and what the 100th would.
- **A read of a table is one operation**: its log, its footers, its data.
- **At a store's latency**: what the run, and its first change, come to on a store 25 ms away, from a run on the demo store.
- **`sonde runs trend`** and *History*: since which run, and which commit, one operation takes more.
- **Fixes in the tool's own calls**: Delta, Iceberg, Lance, Polars, pandas, Arrow, s3fs, Zarr. Each was made in a program, and
  its requests went down (Delta 1,751 → 40, Zarr 506 → 9, Polars 120 → 3).
- [Accuracy](docs/accuracy.md#from-the-problem-to-its-end) is held from the cause to the line, the change, and the
  requests gone, on every change to sonde.

### Fixed

- A finding of a Python data tool names your line, not the library's.
- One mistake is one finding: a table committed to row by row was five.
- Polars reading many small files was not found; Arrow looking whether a directory exists was called polling.

### 中文

看清你的软件对 S3 做了什么：哪一行代码，为了哪一次提交或读取，以及请求之间程序在做什么。发现的问题现在用你所用工具的说法来讲，给出的改法都实际试过。

- 变更（不兼容，[契约](docs/contract.md#breaks)）：运行文件为格式 3，43.0 及更早版本读不了 44.0 的文件，44.0 两种都能读；数据试验中无法比较内容的，以及只多出表提交的，结论为
  `unclear`（无法判断），不再说「经受住」或「有退化」；因为运行做了别的工作而消失的问题为 `gone`，不再说「已修复」；新增发现（`obs.commits`、`obs.relog`，
  `obs.small` 也计入只有一段的小上传）可能需要写进 `[check.findings]`。
- 变更：README 回到主线：你的软件对 S3 做了什么；故障与数据试验在其后。
- 新增：一条时间线（「时间」页与分享网页）：代码行、操作、请求上下对齐，点其中一层，其余层显示对应部分。
- 新增：程序自身的时间分为计算与等待，附内存，以及所在的代码行（Python）。
- 新增：一次操作的用量：一次提交、一次读表、一次上传各用多少请求，其中多少是表的日志与元数据，多少是重复读取，是否一次比一次多，第 100 次会是多少（推算）；读一次表算一次操作。
- 新增：在演示存储上运行，也能估算在 25 毫秒延迟的存储上需要多久，第一项修改省多少。
- 新增：`sonde runs trend` 与「历史」：从哪次运行、哪个提交起，一次操作用得更多。
- 新增：用工具自己的写法给出改法：Delta、Iceberg、Lance、Polars、pandas、Arrow、s3fs、Zarr；每一条都在程序里改过并数过请求（Delta 1,751 → 40，Zarr 506 → 9，Polars 120 → 3）。
- 新增：[准确率](docs/accuracy.md#from-the-problem-to-its-end)从根因、代码行、改法一直检验到请求真的减少，每次改动都运行。
- 修复：Python 数据工具的问题指向你的代码行，而不是库里的；一个错误只报一个发现（逐行提交的表以前报五个）；能发现 Polars 读大量小文件；Arrow 检查目录是否存在不再说成轮询。

## [43.0.0] - 2026-12-23

A verdict you can act on. Where only a run's time says better or worse, sonde runs the program again before it says so.
The trials of the data, killed after a write and two at once, run from the app as from the terminal. And how often sonde
is right is now also measured on jobs of open-source projects, not only on programs of ours ([accuracy](docs/accuracy.md)).

### Changed

What breaks, and why this is a major:

- **`run --verdict` may run the command again**, twice at most, where its time alone says better, worse or unclear, and
  judges by the nearest of the times. Of an unchanged program 42.0 called 1 to 7 runs in 100 better or worse; now 0 of 665
  ([measured](docs/accuracy.md#a-program-that-did-not-change)). For a
  command that must run once: `--once` ([the verdict](docs/cli.md#the-verdict)).
- **"One after another" (`obs.serial`)** is no longer said of a loop whose every key is in the object read before it.

Also:

- A run slowed once by a busy machine is neither what the next is held to, nor widens what its program's runs vary by.
- A run's History opens on its trials, above the charts.
- The README says first what sonde is for: is your data right after a crash?
- Majors are released when something in the contract has to break; the promise of none before April 2027 is withdrawn.

### Added

- **The app tries the data**: `crash` and `two-copies` are among *Try under faults…*, by the engine the CLI has. On the
  demo store they run on one of their own, so what is in yours stays.
- **17 jobs of open-source projects** (Delta, Iceberg, Lance, dlt, DuckDB, Polars, pandas, Arrow, Zarr, smart_open) in the
  accuracy programs, on every change.
- `since.change.againMs`; `x-sonde-named-by` on a read's record: which read's object named its key
  ([run format](docs/dev/run-format.md)).

### Fixed

- A release waits for the timed tests and the app's performance test too: 42.0 went out with one red.
- A larger pool (`obs.pool`) is not offered for a few requests sent all at once: none of them waited for a place.
- SDKs that sonde's fixes and programs are tested with: boto3 1.45.7, JavaScript 3.1196.0, Go s3 1.119.3, Java 2.60.4,
  object_store 0.14.3.

### 中文

结论可以放心照做。只有时间说「更好」或「更差」时，sonde 会先再运行一次程序再下结论。对数据的试验（写入后杀掉、两个副本同时运行）现在也能在
应用里做。sonde 答得对不对，除了自己写的程序，也用开源项目的任务来检验（[准确率](docs/accuracy.md)）。

- 变更（不兼容）：`run --verdict` 在只有时间说更好、更差或不明确时，会再运行命令，最多两次，并按最接近的时间判断。没有改动的程序，42.0
  每 100 次会有 1 到 7 次说成更好或更差；现在 665 次中为 0 次（[测量](docs/accuracy.md#a-program-that-did-not-change)）。只能运行一次的命令用 `--once`（[结论](docs/cli.md#the-verdict)）。
- 变更（不兼容）：每个键都写在上一个读到的对象里的循环，不再报告「逐个请求」（`obs.serial`）。
- 变更：被繁忙的机器拖慢一次的运行，不再作为下一次运行的比较对象，也不再放宽程序的噪声带；运行的「历史」先显示试验，再显示图表；README
  先说 sonde 是做什么的：崩溃之后数据对不对；契约中有东西必须改变时就发布大版本，不再承诺某个日期之前不发布。
- 新增：应用的「在故障下试验」包含 `crash` 与 `two-copies`，与命令行是同一套引擎；在演示存储上用单独的存储运行，不动你的数据。
- 新增：准确率程序中加入 17 个开源项目的任务（Delta、Iceberg、Lance、dlt、DuckDB、Polars、pandas、Arrow、Zarr、smart_open），每次改动都运行；
  `since.change.againMs`；读取记录上的 `x-sonde-named-by`（哪次读取的对象写着这个键）。
- 修复：一次全部发出的少量请求没有在排连接池，不再建议加大连接池（`obs.pool`）；发布前也要等计时测试和应用性能测试通过：42.0 发布时有一项未通过。测试所用的 SDK 已更新。

## [42.0.0] - 2026-12-22

Is the data right? A trial now kills your program after a write and runs it again, runs two at once, and holds what is
left against its own clean runs. And sonde is held to be right itself: its answers on programs whose mistakes are known
are published with every version ([how often it is right](docs/accuracy.md)). A major for verdicts that were wrong
([contract](docs/contract.md#breaks)).

### Changed

What breaks, and why this is a major:

- **A run that leaves fewer objects, with nothing in their place, is `unclear` (5)**, never `better`: 41.0 passed a job
  that wrote 75 of its 100 files, and counted the missing ones as requests saved.
- **`--trial` alone also tries the data** of a program that writes (`crash`, `two-copies`), and exits 1 when it broke.
- **A slow run fixed is `better`**: the noise band is read from the runs at the program's present speed.
- **One lost update is a finding** (`obs.rmw`), where two were seen to overlap; before, three.

Also:

- A trial that found nothing wrong says what it looked at, not that the program is sound.
- The app and the shared page: words in colour have 4.5:1 contrast, held by a lint; the arrow keys and the inspector
  show the same operation, Escape closes it; the trial dialog says why it cannot start.
- Chinese: one word each for replay (重放), credentials (凭证) and amortised (分摊).

### Added

- **`run --trial=crash`** (`crash:N`): the program is killed just after a write, before it hears so, and run again; 2 to
  8 writes, or N. **`run --trial=two-copies`**: two at once, begun together, then one half-way through the other. Broke:
  objects missing or changed. Degraded: more than a clean run leaves, or a run again that fails. Each run starts from the
  same place; on your store, what they made is deleted after, wrong data kept ([trials](docs/trials.md#its-data-after-a-crash-and-of-two-at-once)).
- **`[data]` in `sonde.toml`**: what is right for your program (`ignore`, `may-repeat`, `exact`, `crash`, `two-copies`).
- **`scripts/accuracy.py`**: 120 programs in Python, JavaScript, Go and Java, in CI. One is answered wrongly now: a loop whose every
  key comes from the answer before is offered to be sent at once ("if each key is known before").
- `endpoints test -e NAME`, as every other command names a store.

### Fixed

- **Advice that would have broken a program**: a cache for an object, a listing or a range that changes while it runs.
- **The store's session token reached the program and the run's file** in an `ExpiredToken` or `InvalidToken` body.
- **With `HTTP_PROXY` set nothing was recorded**: the program sent its requests to that proxy. Unsigned forwarding now
  goes through the environment's proxy, as signed does; an instance's own credentials are never asked of one.
- `no-delete` let MinIO's `x-minio-force-delete` through.
- Findings said of programs that are right: HEADs to look for a few, versions of a key read once each, a 304, locks let go on
  a condition, a state file beside small parts; a loop's time counted once a thread.
- A retry that writes under a fresh name is a retry, not a failure dropped.
- A refused upload is told so, not cut off; a store that never answers a redirect no longer holds a request for ever.
- The shared page says what limits the run; on a phone an operation opens over it, not in half of it.
- A program that prints without end no longer fills the app's memory.

### 中文

数据对不对？试验现在会在一次写入之后杀掉程序再重新运行，也会让两个副本同时运行，并把留下的数据与它自己的正常运行对照。sonde 自己
对不对也要受检：它对一组「错误已知」的程序的回答，随每个版本公布（[准确率](docs/accuracy.md)）。这是一个大版本，因为改正了错误的结论
（[契约](docs/contract.md#breaks)）。

- 变更（不兼容）：留下的对象变少、又没有别的对象顶替的运行为「不明确」（5），不再是「更好」：41.0 会放过只写出 100 个文件中 75 个的
  任务，还把缺少的算作节省的请求。
- 变更（不兼容）：单独的 `--trial` 对会写入的程序也试数据（`crash`、`two-copies`），数据损坏时退出码为 1。
- 变更（不兼容）：修好的慢运行判为「更好」：噪声带只取程序当前速度的运行。看到重叠的一次丢失更新即报告（`obs.rmw`），之前要三次。
- 变更：没有发现问题的试验只说看了什么，不再说程序没问题。应用与分享页中彩色文字的对比度不低于 4.5:1；方向键与检查器显示同一个操作，
  Esc 关闭它；试验对话框说明为何不能开始。中文统一为「重放」「凭证」「分摊」。
- 新增：`run --trial=crash`（`crash:N`）在一次写入之后、程序得知之前杀掉它再重新运行，取 2 到 8 次写入或 N 次；`run --trial=two-copies`
  让两个副本同时运行：一次同时开始，一次在另一个运行到一半时开始。对象缺少或改变为「未通过」；多出对象或再次运行失败为「降级」。每次从同样的
  起点开始；在你的存储上，它们写的东西事后删除，数据有误的留下。
- 新增：`sonde.toml` 的 `[data]` 说明什么对你的程序是正确的（`ignore`、`may-repeat`、`exact`、`crash`、`two-copies`）；
  `scripts/accuracy.py`：Python、JavaScript、Go、Java 共 120 个程序，在 CI 中运行；目前已知答错 1 个（每个键都来自上一个应答的循环，仍被建议并发）；`endpoints test -e NAME`。
- 修复：照做会弄坏程序的建议：缓存运行中会改变的对象、列表或区间；存储的会话令牌随 `ExpiredToken`、`InvalidToken` 的应答到达程序并写入运行
  文件；设置了 `HTTP_PROXY` 时录不到请求；`no-delete` 放过 MinIO 的 `x-minio-force-delete`；对正确程序的误报（为找少数对象而发的 HEAD、
  各读一次的版本、304、带条件释放的锁、小分片旁的状态文件，以及按线程重复计算的循环时间）；换新名字重写的重试被当作放弃；被拒绝的上传
  连接被切断；重定向无应答时请求一直挂起；分享页缺少「受什么限制」，手机上操作详情只占半屏；程序不停输出时应用占满内存。

## [41.0.0] - 2026-12-21

Verdicts that hold when the store fails, loops that run where they are pasted, an app that stops a program as a
terminal does, and files from elsewhere that cannot hurt. A run whose every request failed is said to have failed, in
every output, and is never "better"; an SDK's backoff is the throttle's time, not the program's; a pool once judged no
help is offered again when a larger one is faster. No new command, flag or setting. A major for what the JSON says of
a failed run, a failed replay and a trial's backoff ([contract](docs/contract.md#breaks)).

### Changed

What breaks, and why this is a major:

- **A run whose every request failed** (lookups that found nothing aside) has `limit.kind` `failed`, with `limit.why`
  (`unreachable`, `refused`, `keysRefused`, `noBucket`, `allFailed`) and why in its text, decided once in the analysis:
  `-f json`, `--all`, the CLI's head and the app read the same. 40.0's JSON said `program` ("limited by your
  program's own work: 99%"). `limit.why` is in every `show -f json`, not only with `--all`.
- **`run --verdict` and `since.verdict` of a run whose every request failed are `unclear` (5)**, with
  `since.allFailed` and why, never `better` or `same`: a program that caught its errors read `better` (exit 0) once its
  store went away. Such a run is never the run before a later one, nor in its program's noise band.
- **An SDK's wait between the attempts of one call** (backoff after a 503 or a 500) is `limit.parts.throttledMs` or
  `failedMs`, not `programMs`, and the time line says "the SDK waited …" (`time.backoffMs`): a run backing off from
  SlowDown is "limited by throttling", not "by your program's own work: 100%".
- **`replay -e A -e B -f json`**: a store that could not be replayed on is in `stores[]` with its `error` and no
  `run`, `comparison`, `latency` or `relies`; 40.0 left it out while exiting 70. Only `endpoint` is always there.

Also:

- **A larger pool is offered again**: a run held to "a larger pool will not help" is offered one once a run with a
  quarter more requests at once is faster by a tenth; two runs whose request counts differ by more than a tenth are
  never "no faster: the store is the limit" by their times (`poolBefore.requests`).
- **The app's Stop interrupts the program as Ctrl-C does** (SIGINT to its process group, as `sonde run`), so its
  handlers, `finally` and `atexit` run and the requests they send are recorded; still running 3 seconds later, or
  Stop pressed again, it is killed. Windows: Ctrl-C is typed into its console first. Quit and a trial's stop still
  kill at once. A program ended by a signal keeps exit 128 + the signal (130, 137, 139, 143), as the CLI keeps it
  (40.0: 1).
- **The Action keeps a run as the next runs' baseline when its check passed, or on a push when it failed but was
  clear**: with `fail: false` a regressed pull request's run became a baseline, and a change made slower on purpose
  held every later push red (a failed workflow run was never a baseline); a push now moves the baseline, red once.
  Never an unclear run.
- **A trial's `next:` line is its `verify` command** (sonde by its path, the store, `-o … --force`, `--data-dir`);
  `verify` and `verifyArgv` run in `run.cwd`, as agents.md says.
- **`--tls`**: the bundle given to the program also holds the roots your own `AWS_CA_BUNDLE`, `REQUESTS_CA_BUNDLE`,
  `CURL_CA_BUNDLE` and `NODE_EXTRA_CA_CERTS` name: a company's root set there was replaced. The bundle is named by
  what it holds (`bundle-<hash>.pem`), so runs at once with bundles of their own never rewrite it under each other.
- **Redaction masks any header whose name says it holds a credential** (`X-Api-Key`, `X-Auth-Token`, `*token*`,
  `*secret*`, `*password*`, `*cookie*`, …), in recordings and imports alike; before, only S3's own.
- **A run's bucket is its own text**, not a word of a process-wide table: a record is 112 bytes (96), an operation 104
  (88); a million requests read in 389 of their 400 MiB.
- Exit codes are in one table (cli.md's), linked from agents.md and SKILL.md; `check --help` names 64; llms.txt says
  `-e demo` and "unclear". The fault scenarios say "each distinct request's first attempt", as they behave.
- Durations use one minus sign at every size; a percentage from 9.95 to 10 is `10%`, never `10.0%`.
- Chinese: a trial is 试验 everywhere (试运行 is a dry run alone), the clean run 正常运行; why requests had no answer
  is said in Chinese.
- Native Shell 0.10.1 (no API change). Ceph v21.2.1 and RustFS 1.1.0 in integration, both by digest (RustFS 1.1.0 now
  passes full-object CRC32/CRC32C multipart checksums, the batch delete limit and multi-range reads; its minimum part
  size differs from S3's); tokio 1.55, quick-xml 0.43; boto3 1.45.5, the JavaScript SDK 3.1194.0, Go's S3 v1.119.2.

### Added

- A trial's finding names every line of the program that sent a request it gave up on, with a count each (`callers`);
  40.0 named the first.
- `replay -f json`'s dry run (exit 4) writes its plan ([replay-plan](docs/schemas/replay-plan.schema.json)); 40.0
  wrote nothing.
- Fuzzing: an OTLP seed, and a `proxy_admit` target over what the proxy checks of a request before signing it again.

### Removed

- The app's own copy of command scrubbing (about 290 lines of TypeScript): the app asks Rust's, so the two can no
  longer disagree (D-437 overturned).

### Fixed

- **A small `.sonde` from elsewhere could take gigabytes** (a 10 MB file held 2.4 GB in `show`, `share` and the app):
  every reading keeps each field to what sonde writes (an error body 64 KiB, …), and the app keeps a run lean by the
  text it holds, not its compressed size.
- **Colour or conceal sequences in a key, bucket or error code reached the terminal** in `show`'s tables and
  `--requests`: only sonde's own colours pass, each marked afresh per process; the rest is written out (`\e[8m`).
- **Past 65,533 buckets, new ones read `…`** (in the app, in every run opened after, until restart).
- **A store's `SignatureDoesNotMatch`, forwarded to the program, echoed the endpoint's real access key id**: the program
  is told the run's key id.
- **While a run was recorded with an operation open, the app's window stopped half a second each second** on a large
  run: it is answered from the analysis the view was built from. A finding chosen then is held by its id, not its
  place; Stop pressed while a program was still starting opens its run on its operations.
- `check --init` of an incomplete run is refused (64), as `--set-baseline` is: it wrote a budget the run itself
  failed. A run (or its baseline) whose every request failed is unclear in `check` (5), never passed, and refused
  by `--init` and `--set-baseline`; a bucket's name read from a file is cut at 255 bytes. `check`'s "over the baseline since" counts only runs of the same folder and store.
- `run -o FILE --force` of a program that failed writes beside the file, said, not over the run before.
- `sonde import <folder>` hung on a FIFO: it reads regular files only, and says what it passed over.
- `obs.nearranges` with overlapping ranges counts the bytes read twice as saved; it predicted none.
- The Time pane's "Did requests slow down?" says the run's own median, the heat map's.
- Every copy in the app (and the shared page) says "Copied", or that it failed.
- The Action's `run:` with a trailing `# comment` passed `#` and its words to the program.
- `bucket uploads -f json` wrote `-0.0` costs; `check --config FILE` naming no file says so and how to write one; the
  Windows "Not signed" notice lost its path's backslashes; README says the macOS app is for Apple silicon.

### 中文

存储出故障时依然成立的结论、粘贴到哪里都能运行的闭环、像终端一样停止程序的应用，以及伤不到人的外来文件。所有请求都失败的运行
在每种输出里都说失败，永远不会是「更好」；SDK 的退避算作限流时间，而不是程序的；曾被判断无济于事的连接池，在更大连接池更快
时会再次被建议。没有新命令、新参数或新设置。这是一个大版本，因为 JSON 对失败运行、失败回放和试验退避的说法变了
（[契约](docs/contract.md#breaks)）。

- 变更（不兼容）：所有请求都失败的运行（查无对象的查找除外）`limit.kind` 为 `failed`，`limit.why` 说明原因（`unreachable`、
  `refused`、`keysRefused`、`noBucket`、`allFailed`），在分析中一次判定：`-f json`、`--all`、CLI 的标题与应用说法一致。
  40.0 的 JSON 说 `program`（「受限于程序自身的工作：99%」）。`limit.why` 出现在每个 `show -f json` 中。
- 变更（不兼容）：所有请求都失败的运行，`run --verdict` 与 `since.verdict` 为 `unclear`（5），附 `since.allFailed` 与原因，
  不再是 `better` 或 `same`：捕获错误的程序在存储不可用后曾得到 `better`（退出码 0）。这样的运行不会成为后续运行的上一次运行，
  也不计入程序的噪声带。
- 变更（不兼容）：SDK 在同一调用的两次尝试之间的等待（503 或 500 之后的退避）计入 `limit.parts.throttledMs` 或 `failedMs`，
  不再计入 `programMs`，时间一行说「SDK 等待了……」（`time.backoffMs`）：因 SlowDown 退避的运行「受限于限流」。
- 变更（不兼容）：`replay -e A -e B -f json` 中无法回放的存储留在 `stores[]` 中并附 `error`；40.0 退出码为 70 却把它略去。
- 变更：被判定「更大的连接池无济于事」的运行，在同时请求数多出四分之一且快了一成时会再次被建议更大的连接池；请求数相差一成
  以上的两次运行不再凭时间判定「瓶颈在存储」。
- 变更：应用的「停止」像 Ctrl-C 一样中断程序（向进程组发 SIGINT，与 `sonde run` 相同），程序的清理代码得以运行并被录制；
  3 秒后仍在运行或再次按下「停止」才结束它。Windows 上先向控制台输入 Ctrl-C。被信号结束的程序记为 128 + 信号号，与 CLI 一致
  （40.0 为 1）。
- 变更：Action 在检查通过时、或在 push 上检查失败但结论明确时，把运行保存为后续运行的基线（有意变慢的改动合并后，基线随之前移，
  只红一次；不明确的运行从不作基线）。试验的 `next:` 即其 `verify` 命令；`verify` 在 `run.cwd` 中运行。
- 变更：`--tls` 给程序的证书包同时包含你自己的 `AWS_CA_BUNDLE`、`REQUESTS_CA_BUNDLE`、`CURL_CA_BUNDLE`、
  `NODE_EXTRA_CA_CERTS` 所指的根证书。名称表明含有凭据的请求头（`X-Api-Key`、`*token*`、`*secret*` 等）在录制与导入中
  一律遮盖。运行的桶名改为运行自己的文本。
- 变更：退出码只在 cli.md 一张表中；时长统一用一个负号，9.95%–10% 显示为 `10%`。中文中「试验」统一为试验（试运行只指 dry
  run），「正常运行」统一；请求无应答的原因以中文说明。Native Shell 0.10.1；集成测试使用 Ceph v21.2.1 与 RustFS 1.1.0（均按
  digest 固定）；tokio 1.55、quick-xml 0.43 及各 SDK 补丁版本。
- 新增：试验发现列出发送被放弃请求的每一行代码及次数（`callers`）；`replay -f json` 的演练输出计划；OTLP 的 fuzz 种子与代理
  请求检查的 fuzz 目标。
- 移除：应用中命令脱敏的 TypeScript 副本，改用 Rust 的实现（推翻 D-437）。
- 修复：外来的小 `.sonde` 文件可能占用数 GB 内存；终端中键、桶或错误码里的颜色与隐藏控制序列；超过 65,533 个桶后显示为
  `…`；转发给程序的 `SignatureDoesNotMatch` 回显终端节点的真实 access key id；录制中打开操作时应用窗口每秒卡顿半秒；录制中
  选中的发现会变成另一条；程序启动中按「停止」不打开其操作页；`check --init` 接受不完整的运行；`check` 的「自……起超出基线」
  混入其他目录或存储的运行；`run -o --force` 覆盖之前的运行；导入目录遇到 FIFO 卡住；重叠区间的节省字节；时间面板两个中位数；
  应用中复制没有提示；Action `run:` 末尾的 `#` 注释；`-0.0` 费用；缺少 `--config` 文件的提示；Windows 未签名提示的反斜杠；
  README 说明 macOS 应用仅支持 Apple 芯片；所有请求都失败的运行（或其基线）在 `check` 中为不明确（5），`--init` 与
  `--set-baseline` 拒绝它；从文件读取的桶名截断到 255 字节；`--tls` 证书包按内容命名，同时运行的录制不再互相改写。

## [40.0.0] - 2026-12-16

One recording path, heads that never contradict, Native Shell 0.10, and CI that tells the truth. A run's head gives
one verdict on what limits it, and says why when every request failed; a trial no longer calls a read the SDK gave up
on survived. The app's Run holds a run to its program's runs before and ends its program with the app, as `sonde run`
does. No new command, flag or setting. A major for one reading: a full pool that more at once did not help is
`limit.kind` `firstByte`, not `concurrency` ([contract](docs/contract.md#breaks)).

### Changed

What breaks, and why this is a major:

- **One verdict on what limits a run**: requests queued at the client's most whose pool is judged not to help (more
  at once flat, a larger pool than the run before's no faster, or the run before's said so) are the store's limit,
  "limited by waiting for the store's first byte … a larger pool will not help", not "limited by the client's
  concurrency" and then "the store is the limit". `limit.kind` is `firstByte` there (as identical later runs already
  read), with `limit.atOnce` kept; `concurrency` only where a larger pool is offered (`obs.pool`).

Also:

- **Runs recorded in the app are held to their program's runs before**, as `sonde run`'s are: one function reads
  `heldFindings` and `poolBefore` for both (`fixloop::hold`), so identical runs recorded in the app no longer flip
  `obs.serial` or `obs.pool` between new and fixed.
- **The app's program ends with the app**: an app killed or crashed ends the program its Run started, with its process
  group, by the guard `sonde run` uses (Linux, macOS); on Windows its pseudo-console closes with the app, and the
  program with it (no Job Object: D-677). `sonde run`'s guard is a shell's `read`, ready before the program starts, so
  only a sonde killed between the program's start and telling the guard its id (no wait between them) leaves it
  running; a guard never told one is waited for, never left a zombie.
- **Native Shell 0.10.0** (was 0.9.0). On Windows 11 the sidebar and toolbar show the window's Mica, light and dark
  alike, and buttons, focus rings and selections take the system's accent colour (the theme's own blue in an
  appearance where the accent is too faint for text, below 3:1).
- **CI**: the nightly is rerun once when it is red only because GitHub gave a macOS job no runner; any other red stays
  red. Integration tests run against Ceph 21.2 beside 20.2, each with its own held verdicts (Dependabot #91).

### Added

- **The app**: a middle click on a run in the runs list opens it in its own window; the runs list, the Time pane and
  a run's plan fade out at an edge where more continues.

### Removed

- **The app's Linux workarounds** for a new window's size and for menu shortcuts: Native Shell 0.10 fixes both.

### Fixed

- **A trial of a read made several times** (three identical LISTs) no longer says "survived" when the SDK gave up on
  one: a call the SDK numbered that ended in error, with fewer answers than the clean run and as many calls, is a read
  given up ("gave up on 1 failed read", with the attempts to allow); the SDK's own next attempt is a retry, never "read
  again later". A loop polling for a fixed time, which makes fewer calls when backoff uses the time, still survives.
- **A run whose every request failed says why in place of the limit**, as the app does: a store never reached no
  longer gets "limited by your program's own work: 98%", and its next step names the endpoint (`sonde endpoints test
  dead`); refusals say "every request failed (AccessDenied)". An invalid bucket name beside NoSuchBucket is said by its
  codes, not "no bucket".
- **`sonde runs` lists a run written with `-o`** from this folder, `~`, or a folder or two up (`../wd/r.sonde`), not by
  its whole path (~200 columns); `-f json` keeps the whole path.
- **The app writes no signal from an effect of its own** (Native Shell 0.10 warns of it in debug builds).
- **A flaky test**: `a_run_again_says_only_what_changed` asked for the time line alone, but where a run's time is said
  (its own line or the limit's) depends on the demo store's load.

### 中文

一条录制路径、不再自相矛盾的标题、Native Shell 0.10，以及说真话的 CI。运行的标题对受限于什么只给一个结论，所有请求都失败时
说明原因；试验不再把 SDK 已放弃的读取说成存活。应用的「运行」与 `sonde run` 一样承接程序上一次运行的结论，并在应用结束时结束
它的程序。没有新命令、新参数或新设置。这是一个大版本，因为一处解读：同时多发无济于事的满连接池，`limit.kind` 为 `firstByte`
而非 `concurrency`（[契约](docs/contract.md#breaks)）。

- 变更（不兼容）："受限于"一行只给一个结论：请求在客户端上限处排队、但判断连接池无济于事（同时多发没做得更多、比上一次运行
  更大的连接池并不更快，或上一次运行已这样判断），就是存储的瓶颈——"受限于等待存储返回首字节……更大的连接池无济于事"——而
  不再先说"受限于客户端的并发"再说"瓶颈在存储"。此时 `limit.kind` 为 `firstByte`（相同的后续运行本就如此），保留
  `limit.atOnce`；只有提供更大连接池（`obs.pool`）时才说 `concurrency`。
- 变更：应用中录制的运行与 `sonde run` 一样承接同一程序上一次运行的结论：`heldFindings` 与 `poolBefore` 由同一函数
  （`fixloop::hold`）为两者读取，应用中录制的相同运行不再在 new 与 fixed 之间来回翻转 `obs.serial` 或 `obs.pool`。
- 变更：应用的程序随应用结束：应用被杀死或崩溃时，它的「运行」启动的程序连同进程组一并结束，用的是 `sonde run` 的守护
  （Linux、macOS）；在 Windows 上伪控制台随应用关闭，程序随之结束（不用 Job Object：D-677）。`sonde run` 的守护改为程序
  启动前就绪的 shell `read`，只有在程序启动后、告诉守护其进程号之前（两者之间没有等待）被杀死的 sonde 会留下程序；未被告知
  进程号的守护会被等待结束，不会留下僵尸进程。
- 变更：Native Shell 升级到 0.10.0（原为 0.9.0）。在 Windows 11 上，侧栏和工具栏透出窗口的 Mica 材质，浅色和深色都一样；
  按钮、焦点框和选中项使用系统的强调色（强调色在某一外观下作为文字对比度不足 3:1 时，该外观仍用主题自己的蓝色）。
- 变更（CI）：夜间运行仅因 GitHub 未给 macOS 任务分配运行器而失败时，自动重跑一次；其他失败照旧标红。集成测试同时针对
  Ceph 21.2 与 20.2，各自保留其判定结果（Dependabot #91）。
- 新增（应用）：在运行列表里用鼠标中键点一个运行，会在单独的窗口中打开它；运行列表、时间面板和运行的计划在后面还有内容的
  边缘处淡出。
- 删去：应用在 Linux 上针对新窗口尺寸和菜单快捷键的两个变通做法，Native Shell 0.10 已修复这两个问题。
- 修复：对同一读取发出多次的程序（三次相同的 LIST）在试验中，SDK 放弃了其中一次时不再说"存活"：SDK 编号的尝试以错误结束、
  且程序得到的回答比干净运行少而调用不少于干净运行的调用，算作放弃的读取（"放弃了 1 次失败的读取"，并给出应允许的尝试次数）；
  SDK 自己的下一次尝试是重试，不再是"稍后再次读取"。按固定时长轮询的循环因退避占用时间而调用更少，仍算存活。
- 修复：所有请求都失败的运行与应用一样，以原因代替"受限于"一行：无法连到存储时不再说"受限于你的程序自身的工作：98%"，下一步
  写出端点（`sonde endpoints test dead`）；被拒绝时说"每个请求都失败了（AccessDenied）"。与 NoSuchBucket 并存的无效桶名按其
  错误码说，不再说"没有这个桶"。
- 修复：`sonde runs` 列出用 `-o` 写出的运行时，从当前文件夹、`~` 或上一两级文件夹起写路径（`../wd/r.sonde`），而不是完整路径
  （约 200 列）；`-f json` 仍是完整路径。
- 修复：应用自身的 effect 不再写入信号（Native Shell 0.10 在调试构建中会对此发出警告）。
- 修复：一个不稳定的测试：`a_run_again_says_only_what_changed` 只认单独的时间一行，而运行的时间说在自己那一行还是"受限于"
  那一行，取决于演示存储的负载。

## [39.0.0] - 2026-12-17

What sonde says made true, loops that close, and a simpler CLI. A run that did not end whole is said incomplete and
never judged or kept as a baseline; one sonde was killed in is recovered, and its program ends with sonde.
`obs.pool` no longer flips on identical runs and says when the store, not the pool, is the limit; trials count a
read's attempts by its call and hold early retries only against SDKs that wait. The CLI has fewer flags: one
`--trial`, one way to name the run before, no plan ids, one `[check.findings]` table. The app says why a run, an
endpoint test, buckets, a file or the config failed, and what to do next; its charts count what they say. A major:
[contract](docs/contract.md#breaks).

### Changed

What breaks, and why this is a major:

- **`run --fault S` is `run --trial=S[,…]`**; `--trial` alone tries the scenarios chosen (or `sonde.toml`'s).
  `verify` and a trial's `next:` write it so.
- **`share B RUN`** replaces `share --baseline B RUN`: the run before is the first of two (a run, `auto` or an https
  URL), as `check --baseline` takes it. The Action passes it so.
- **`[check] expect = { "id" = "why" }` is `[check.findings]`'s `"id" = "why"`**: a count is a finding known, a reason
  one kept on purpose. The old key is refused (64), naming the new table; a table of reasons alone holds no other
  finding, as `expect` alone did. The app's "Copy as expected" copies the new line.
- **`bucket abort-uploads --older-than-days N` is `--days N`**, as `lifecycle` has it; `--plan ID` is gone from both
  (`--yes` confirms the same command's latest dry run, as before).
- **An incomplete run** (sonde killed as it recorded, or requests not written) is never a baseline (`--set-baseline`
  and `check --baseline` refuse it, 64; `baseline auto` passes over it), never the run another is compared with, and
  its verdict is `unclear`: `check` passes none (5). **A full disk during `run`** exits 70 (unless the program
  failed), saying how many requests were lost.
- **`runs prune --keep N` keeps each program's newest N** by when the file was written (38.0 kept N in all, an import
  by its log's time, so fresh imports went); an incomplete, failed or empty run counts for none; the app's shared
  page goes with its run.
- **`share` refuses a run past what a browser opens** (~180 MB of its document, some 100k boto3 requests): exit 70,
  nothing written, send the `.sonde` file. 38.0 wrote a page that would not open.
- **A HAR or gzip cut short is bad data** (65, was 64), as a CloudTrail file is. **`show --by -f json`'s `p50Ms`,
  `p95Ms`, `p99Ms` are null** (text "—") for an untimed run (CloudTrail), not 0.
- **`run --verdict`**: `obs.pool` new or fixed is neither worse nor better (the time says whether a larger pool
  worked). **`endpoints test -f json`** asks STS nothing once the test failed (`identityNote` null).
- **Exit codes are written once** ([cli.md](docs/cli.md#exit-codes)): 5 is `unclear` and 6 "the program failed" in
  help, docs, agents.md and SKILL.md alike. No code's meaning changed.

### Added

- **A killed run is recovered**: `show FILE` or `sonde runs` puts a `run -o FILE` killed before its file was in place
  there, incomplete. The program sonde started ends when sonde does, even on SIGKILL. `show` says `· incomplete`,
  `runs` says it in the exit column; `run.incomplete`, `since.incomplete`, `runs[].incomplete`.
- **`obs.pool` is judged against the program's run before** (`run.poolBefore`): once more at once did not help, runs
  that cannot tell are held there; a larger pool that made the run no faster is said to be the store's limit, and
  no larger one is offered (38.0 took DuckDB from 4 to 128 at once with the time flat).
- **`endpoints test -f json` says what failed** (`failure`: `credentials`, `unreachable`, `keysRefused`, `other`); the
  app says the four with their own next step, and tests a new or edited endpoint as it is saved.
- **An imported log's requests given up on `ExpiredToken`** say to upgrade an SDK older than the one that refreshes
  credentials itself (Java 2.61, boto3 1.45, Go v2 1.50, JS 3.1190, CLI 2.44), else that they came expired.
- **`show`, `share` and `check` with no run named** take the newest import when the folder recorded none (was 64);
  `show` says which run it took on stderr, as `check` does.
- **The AWS SDK for Python v4** is a known SDK. sonde's own S3 client waits as `x-amz-retry-after` asks; a store's
  own `Retry-After` (Ceph 21.2's rate limits) is read. `show`/`check -f json` give `verifyArgv`, `verify` as words to
  run with no shell. A program using DuckDB that failed or sent nothing through sonde is told DuckDB ignores
  `AWS_ENDPOINT_URL`.
- **The app's charts**: requests in flight are a band of their own under the bars, with their own scale; the median
  over time is a point every 5 requests or more, with the program's run before dashed; retries are drawn as their
  amplification (×1 up), and the burst the sentence names is marked there and on the timeline; Flows' prefixes are
  numbered as its note lists them; two runs compared mark each run's failures.

### Removed

- **CLI**: `run --fault`, `share --baseline`, `bucket … --plan`, `abort-uploads --older-than-days`, `[check] expect`
  (each above); `run`'s own keys-refused line (the limit says it); in text, the provisional prediction line (JSON
  keeps it) and lines that said a thing twice ("its own work", "replayed without them", `check`'s budget and
  baseline rows of one figure, now one row).
- **The app**: File › Search (⌘K and the toolbar's field stay); Find where nothing is open; Endpoints' "Import from
  AWS profiles…" while there are none; the Record form's own policy (a recording takes the `[record] policy` of the
  command bar's folder, as a program run there does).

### Fixed

- **What a run says is true**: "sonde could not reach URL" only when the store was not reached (not when the program
  hung up mid-upload, recorded now with the bytes that arrived); no "every request failed (0)"; `obs.pool` says how
  many requests were at once, not "a pool of 32"; DuckDB's fix never sets `async_threads` below its default nor
  `read_ahead_depth = -1`; a run timed to the second says no "up to N at once".
- **The plan ranks by time on the demo store too**; a finding with no fix and no place in the code ranks after one
  with either.
- **Trials count a read's attempts by its call** (`amz-sdk-request`): three GETs given up after 3 attempts are "gave
  up on 3 failed reads", and the advice is more attempts (twice those seen, at least 5; boto3's
  `total_max_attempts`), not "turn its retries on" to standard mode. Early retries are held only against SDK
  versions that wait as `x-amz-retry-after` asks (botocore 1.44, CLI 2.40, Go v2 1.48, Java v2 2.58, JS v3 3.1166,
  Python v4).
- **Fixes**: small files written as one JSONL take their reads with them and get a verdict (38.0: "workload changed",
  exit 5); the polled-key fix waits until the program's own deadline, not 10 minutes.
- **Imports**: an access log with a note or blank lines above it, or cut mid-line, is read; an imported log's
  requester is shared with its user agent (an access log of a million requests in about half the memory).
- **Hints**: every example and hint says `-e demo`; the demo store answers `?default-storage-class` and NoSuchBucket
  names its buckets; a trial's `next:` keeps `--name`; `check` with nothing to check once a baseline is set points to
  `--baseline auto`; a run's file that cannot be written names its path; `bucket` writes as `run` and `show` do;
  `runs prune --yes` drops the deleted runs' typed commands at once.
- **The app says why, and what next**: a config.toml that does not load (not a first launch: Reveal file, Reload); a
  run whose every request failed is headed by why, as the CLI says it (38.0: "Limited by your program's own work");
  a program that exits before its first request shows its exit and last lines; buckets that cannot be listed say why
  in the place; a dropped file opens as File › Open does, with its reason. A run keeps its command as typed
  (`>&2`, not `> & 2`). The Sizes chart counts bodies as bodies; a chart's sentence is never cut. Split handles show
  the keyboard; the Welcome's demo has the focus at launch; status dots read "answered" or "not found"; Settings ›
  Files shows Windows paths in their own form.
- **CI**: the app's Linux tests' longest part is shorter (the layout's least sizes beside the desktop tests) and no
  UI job builds its crates twice; Windows' tour runs on 1920×1080 and the tour settles by layout. Dependabot's #86,
  #96, #97, #98, #99 and nine Rust patch releases.

- **An incomplete run, said alike everywhere**: `check -f markdown` (the pull request's comment) of an incomplete run
  that would pass says `unclear: the run is incomplete …` ⚠️, as text, `-f github` and the exit (5) do, not "within its
  baseline ✅" with the cut-short counts as a gain; nothing is said of it against the baseline (figures, kinds, findings
  gone, bytes read, "Tighten the budget"). `check -f json` has `run.incomplete`, and its `since` is the run's. The
  Action takes 5 as a check that did not pass (`passed: false`, the comment written, the Verdict "unclear"), and tells
  sonde's own 70 (requests not written) from the program's: sonde failed, and the run is not kept as a baseline. A run
  recovered (or put by `run -o`) where a deleted run was no longer takes its exit code, title or trials from the
  folder's index. `check`'s 5 is in cli.md, agents.md, the skill and `check --help` alike. On Windows, a stopped run
  `show` has just finished stays incomplete (a finished, compressed run is never taken for one being recorded).

### 中文

让 sonde 说的话属实，让闭环走通，让 CLI 更简单。没有完整结束的运行标为不完整，不作判定，也不当基线；录制时 sonde 被杀的运行
可以找回，它启动的程序随 sonde 一起结束。`obs.pool` 在相同的运行之间不再时有时无，并会指出瓶颈是存储而非连接池；试验按调用
计算一次读取的尝试，只对会等待的 SDK 追究提前重试。CLI 的参数更少：一个 `--trial`，指明上一次运行只有一种写法，没有计划 id，
`[check.findings]` 一张表。应用会说明运行、端点测试、桶、文件或配置为何失败及下一步；图表所数即所说。这是一个大版本：
[契约](docs/contract.md#breaks)。

- 变更（不兼容）：`run --fault S` 改为 `run --trial=S[,…]`；单独的 `--trial` 试验选出的（或 `sonde.toml` 中的）场景。`verify` 与
  试验的 `next:` 也这样写。
- 变更（不兼容）：`share B RUN` 取代 `share --baseline B RUN`：上一次运行是两个参数中的第一个（运行、`auto` 或 https URL），与
  `check --baseline` 相同。Action 随之更新。
- 变更（不兼容）：`[check] expect = { "id" = "原因" }` 并入 `[check.findings]`，写作 `"id" = "原因"`：数字是已知的发现，原因是有意
  保留。旧键被拒绝（64）并指出新表；只含原因的表不约束其他发现，与原先只有 `expect` 时相同。应用的"复制为预期"复制新写法。
- 变更（不兼容）：`bucket abort-uploads --older-than-days N` 改为 `--days N`（与 `lifecycle` 一致）；两者都去掉 `--plan ID`
  （`--yes` 仍确认同一命令最近一次预演）。
- 变更（不兼容）：不完整的运行（录制时 sonde 被杀，或请求没写下）永不作基线（`--set-baseline` 与
  `check --baseline` 拒绝，64；`baseline auto` 跳过），不作别的运行的比较对象，判定为 `unclear`：`check` 不让它通过（5）。`run` 时磁盘满：退出码 70（程序自己失败时除外），并说出丢了多少请求。
- 变更（不兼容）：`runs prune --keep N` 按文件写下的时间为每个程序各留最新 N 个（38.0 总共留 N 个，导入按日志时间排，刚导入的
  会被删）；不完整、失败或没有请求的运行不占名额；应用的分享页随运行一起删除。
- 变更（不兼容）：`share` 拒绝超出浏览器可打开大小的运行（文档约 180 MB，约 10 万个 boto3 请求）：退出码 70，不写文件，提示发送
  `.sonde` 文件。38.0 会写出打不开的页面。
- 变更（不兼容）：被截断的 HAR 或 gzip 视为数据损坏（65，原为 64），与 CloudTrail 一致。没有计时的运行（CloudTrail），
  `show --by -f json` 的 `p50Ms`、`p95Ms`、`p99Ms` 为 null（文本为"—"），而非 0。
- 变更（不兼容）：`run --verdict` 把 `obs.pool` 的新增或修复视为既不变差也不变好（更大的连接池有没有用由时间说明）。
  `endpoints test -f json` 测试失败后不再询问 STS（`identityNote` 为 null）。
- 变更：退出码只在 [cli.md](docs/cli.md#exit-codes) 写一次：帮助、文档、agents.md 和 SKILL.md 中 5 一律是 `unclear`，6 一律是
  "程序失败"。各码含义不变。
- 新增：被杀的运行可找回：`run -o FILE` 在文件就位前被杀，下次 `show FILE` 或 `sonde runs` 会把它放到原位，标为不完整。sonde 结束
  （哪怕 SIGKILL）时，它启动的程序也随之结束。`show` 标 `· incomplete`，`runs` 在退出码一栏标出；JSON 有 `run.incomplete`、
  `since.incomplete`、`runs[].incomplete`。
- 新增：`obs.pool` 对照程序的上一次运行来判断（`run.poolBefore`）：一旦同时多发无济于事，之后看不出的运行保持这一结论；更大的
  连接池没有让运行更快时，说明瓶颈在存储，不再建议更大的连接池（38.0 让 DuckDB 从同时 4 个一路加到 128，时间纹丝不动）。
- 新增：`endpoints test -f json` 说明失败的是什么（`failure`：`credentials`、`unreachable`、`keysRefused`、`other`）；应用对这四种
  情况各给下一步，并在保存新建或编辑的端点时测试它。
- 新增：导入日志中因 `ExpiredToken` 被放弃的请求会说明：SDK 早于能自行刷新凭证的版本（Java 2.61、boto3 1.45、Go v2 1.50、
  JS 3.1190、CLI 2.44）就升级，否则提示凭证来时已过期。
- 新增：不指定运行时，`show`、`share`、`check` 在本目录没有录制过运行时取最新的导入（原为 64）；`show` 在 stderr 说明取的是
  哪个运行，与 `check` 一致。
- 新增：识别 AWS SDK for Python v4。sonde 自己的 S3 客户端按 `x-amz-retry-after` 等待；也读取存储自己的 `Retry-After`（Ceph 21.2
  的限流）。`show`/`check -f json` 给出 `verifyArgv`：`verify` 拆成参数，不经 shell 运行。用 DuckDB 的程序失败或没有请求经过
  sonde 时，提示 DuckDB 不读 `AWS_ENDPOINT_URL`。
- 新增（应用的图表）：并发中的请求是柱子下方单独的一条带，有自己的刻度；中位数随时间每点至少 5 个请求，并以虚线画出程序上一次
  运行的；重发画成放大倍数（自 ×1 起），句中所说的失败集中时段在该图和时间线上标出；流向图的前缀按图下说明编号；两次运行对比时
  标出各自的失败。
- 删去（CLI）：`run --fault`、`share --baseline`、`bucket … --plan`、`abort-uploads --older-than-days`、`[check] expect`（见上）；
  `sonde run` 单独的"密钥被拒"一行（由限制说明给出）；文本中临时的预测一行（JSON 保留），以及重复的行（"its own work"、
  "replayed without them"、`check` 中预算与基线限定同一数值的两行，现合为一行）。
- 删去（应用）：文件 › 搜索（⌘K 和工具栏的搜索框仍在）；未打开任何内容时的"查找"；没有 AWS 配置文件时端点页的"从 AWS 配置文件
  导入…"；"录制"表单自己的策略选项（录制采用命令栏所在文件夹的 `[record] policy`，与在那里运行的程序相同）。
- 修复：运行所说属实："sonde could not reach URL"只在确实没连上存储时才说（程序上传中途挂断时不说，并按实际到达的字节记录）；
  不再说"every request failed (0)"；`obs.pool` 说同时有多少请求，而不是"32 个连接的连接池"；DuckDB 的修复不再把 `async_threads`
  设得低于默认，也不再写 `read_ahead_depth = -1`；时间只到秒的运行不再说"最多同时 N 个"。
- 修复：在 demo 存储上计划同样按时间排序；没有修复也没有代码位置的发现排在有其一的发现之后。
- 修复：试验按调用（`amz-sdk-request`）计算一次读取的尝试：三个尝试 3 次后放弃的 GET 是"放弃了 3 次失败的读取"，建议增加尝试
  次数（观察到的两倍，至少 5；boto3 用 `total_max_attempts`），不再对 standard 模式说"打开重试"。提前重试只针对按
  `x-amz-retry-after` 等待的 SDK 版本（botocore 1.44、CLI 2.40、Go v2 1.48、Java v2 2.58、JS v3 3.1166、Python v4）。
- 修复（修复建议）：小文件合写成一个 JSONL 时，对它们的读取随修复一起消失，并有判定（38.0："工作量变了"，退出 5）；轮询键的修复
  等到程序自己的期限，而不是 10 分钟。
- 修复（导入）：开头有注释或空行、或从行中间截断的访问日志也能读取；导入日志的请求者与用户代理共享存放（一百万请求的访问日志
  内存约减半）。
- 修复（提示）：所有示例和提示都用 `-e demo`；演示存储回答 `?default-storage-class`，NoSuchBucket 说出有哪些桶；试验的 `next:`
  保留 `--name`；设了基线后 `check` 无可检查时指向 `--baseline auto`；运行文件写不下时说出路径；`bucket` 的输出与 `run`、`show`
  一致；`runs prune --yes` 立即删除已删运行的原始命令。
- 修复（应用说明原因和下一步）：无法加载的 config.toml（不再像首次启动：显示文件、重新加载）；所有请求都失败的运行以原因为标题，
  与 CLI 一致（38.0："受限于程序自身的工作"）；程序在第一个请求前就退出时，显示退出码和最后几行输出；列不出桶时在主区域说明
  原因；拖入的文件与"文件 › 打开"一样打开并给出原因。运行保存输入时的命令（`>&2`，不是 `> & 2`）。大小图把正文按正文计数；
  图表说明句不再截断。分隔条在键盘聚焦时可见；启动时焦点在欢迎页的演示上；状态点读作"已应答"或"未找到"；设置 › 文件在 Windows
  上以系统自己的形式显示路径。
- 修复（CI）：应用 Linux 测试最长的部分变短（布局的最小尺寸与桌面测试并行），UI 任务不再把 crate 构建两次；Windows 的巡览在
  1920×1080 上运行，巡览按布局稳定后再走。合入 Dependabot 的 #86、#96、#97、#98、#99 和九个 Rust 补丁版本。

- 修复（不完整的运行处处说法一致）：本可通过但不完整的运行，`check -f markdown`（拉取请求的评论）写 `unclear: the run is
  incomplete …` ⚠️，与文本、`-f github` 和退出码（5）一致，不再写"within its baseline ✅"并把被截断的计数当作改进；不再拿它与
  基线比较（数字、请求种类、消失的发现、读取字节、"Tighten the budget"）。`check -f json` 新增 `run.incomplete`，其 `since`
  取自该运行。Action 把 5 当作未通过的检查（`passed: false`，评论照发，Verdict 为"unclear"），并区分 sonde 自身的 70（请求
  未写入）与程序的 70：说明是 sonde 失败，且该运行不保留为基线。在已删运行原路径上恢复（或由 `run -o` 放置）的运行，不再从
  索引继承旧运行的退出码、标题或试验。`check` 的 5 在 cli.md、agents.md、技能说明和 `check --help` 中一致。在 Windows 上，
  `show` 刚收尾的中断运行仍标为不完整（已完成并压缩的运行不会被当作正在记录）。

## [38.0.0] - 2026-12-15

Verdicts that don't flip on identical runs, loops that close from the first push, and the 2026 SDK defaults read
right. Only the time moving says `worse` or `better` only clearly past the noise; a loop near its threshold holds;
a diagnosis asks for no pointless fix, and `verify` predicts the plan's saving. The Action passes its first push and
keeps it as the baseline; a run limited by its client's pool gets a diagnosis with the settings (DuckDB 2.0's
included). Trials tell retries that are off from a spent retry quota; the bucket's default storage class is named
and Intelligent-Tiering priced. The Time board is navigable by its groups and says more per prefix. CI's nightly is
red only for the product. A major: [contract](docs/contract.md#breaks).

### Changed

What breaks, and why this is a major:

- **`check` with nothing to check** has its own `-f json` code, `nothing-to-check` (was `usage`; still exit 64), and
  names `sonde check RUN --init`. **The GitHub Action passes a first push** with no baseline and no limit (a notice),
  keeps its run as the baseline and still writes the report and the comment, where 37.0 failed every push until
  configured. `baseline: none` or a named run still fails; `sonde check` itself is unchanged.
- **A bucket's `GET`/`PUT ?default-storage-class`** is `GetBucketDefaultStorageClass`/`PutBucketDefaultStorageClass`
  (an operation's `kind`, a scenario's `on`, CloudTrail and access logs); 37.0 named them `ListObjects` and `Unknown`.

### Added

- **Time-only verdicts say `unclear` until clearly past the noise.** When only the time moved, `run --verdict`,
  `since.verdict` and `verify` say `worse` or `better` only past 1.5 × a band read from 3+ runs (3 × a band of fewer,
  or one run's room); between, `unclear` (exit 5), "run it again" (a changed command or workload is said as the
  reason instead). `since.change.noiseRuns` says how many runs the
  band is from. 40 identical runs on a local store: 2 false `worse` before, none now. `check`'s `waiting` row held to
  a baseline fails only past half its room again; between, it passes `unclear`.
- **Hysteresis for findings of the run's timing alone** (`obs.serial`, `obs.pool`): a loop the program's run before
  found is found down to 50 ms (`heldFindings` in the run's header); one saving under 200 ms is `nearThreshold`.
  `check` fails no run for one near its threshold (`check.near`, said on a line) and never says one gone. They no
  longer count in the noise band's fingerprint, so the band forms on a program whose loop came and went.
- **A run limited by its client's pool** says whether more at once got more done (`limit.atOnce`: `rises`, `flat`,
  `narrow`) and, unless flat, how to have more (`limit.fixes`): DuckDB 2.0's `http_client_pool_capacity`,
  `async_threads` and `read_ahead_depth` (D-609), boto3's `max_pool_connections`, Java's `maxConcurrency`, JS's
  `maxSockets`, Go's `MaxIdleConnsPerHost`. It is a diagnosis of its own (`obs.pool`), so the plan leads to it; its
  saving is modelled only when more at once got more done, else said not known.
- **Trials read the SDK's retry mode** from its user agent (`retryMode`) and say why retries stopped
  (`retriesStopped`: `off`; `quota`, the SDK's retry quota spent partway through a burst; `attempts`): a spent
  quota's fix is fewer calls failing at once or adaptive mode, not more attempts. Each injected 503 SlowDown and 429
  carries `x-amz-retry-after: 500`, and the verdict says retries sent sooner by botocore, which waits as asked
  (`retryAfterMs`, `retryAfterEarly`).
- **`sonde bucket size` prices Intelligent-Tiering's monitoring** (on AWS) and says its objects under 128 KiB, which never tier down
  (`tieringSmall`); `obs.small` says when small objects land in INTELLIGENT_TIERING, asked for or by the bucket's
  default.
- **`check --init -f json` says `maxErrors`**; `max-requests` is rounded up with one request of room at least (a
  baseline of 0 requests gets 0).
  **`verifyMissing`** says why of every run with no `verify`. **Usage errors name their next step** (`hint`).
- **The app's Time board** has a strip of its groups (Traffic, Latency, Errors, Where) that stays at the top and jumps
  to each; a group folds by its head and stays folded. A new chart, "Which prefixes were slow or failed, and when?",
  draws each prefix's p95 over the run with failed and throttled slices ringed; the saturation chart rings where the
  store throttled; the errors chart names a burst; a saving's bar opens its finding and fix.
- **The app's perf tests** hold startup to the first screen (0.4 s headless) and a still Time pane of 100,000
  operations doing no work at all. A weekly, non-gating workflow runs the app's tests against Native Shell's main.

### Fixed

- **A diagnosis asks for no pointless fix**: requests one after another that the other members' fix leaves under 2 of
  (a key read 40 times, cached) are no member, and "the other 1 request 8 at once" is never said.
- **`verify` predicts the plan's saving**: a fixed finding's `predicted` is its share of its diagnosis's `savesMs`, so
  each request's time counts once (37.0 predicted 155 ms of a 108 ms plan); a saving past the prediction but within
  the noise reads so, not "within the prediction".
- **Retry advice for the 2026 defaults** (botocore 1.44, standard mode, 3 attempts, a 500-token quota) names standard
  mode and leaves attempts at the default; `max_attempts` only where attempts ran out. An `ExpiredToken` sent again
  into an answer is no failure given up, nor an `obs.errors` finding.
- **OpenTelemetry import** reads a span's status from `rpc.response.status_code`/`rpc.status_code` or `error.type`
  when its HTTP status is missing. A generic `error.type` (`ClientError`, the Java SDK v1's `AmazonS3Exception`)
  leaves the S3 code to the exception event: its type, else its message.
- **A saved `verify` run again** writes over its own run (`--force` in the printed command) instead of exiting 64.
- **`share` packs the run gzipped** in the page: a 300,000-request run's 285 MB → 24 MB; pages shared before open.
- **The app**: "The slowest 5" bar is gone when none of their time could be split; latency bands draw no lone spikes
  from slices of a request or two; the size buckets' labels don't overlap; the at-once axis has whole, even ticks;
  Flows labels no middle column over its ribbons; a fix's code wraps in the inspector; in a short window the run's
  header folds to its command while the board is scrolled; the Output tab shows only where a run has output;
  Settings' pages are a list down the left on Windows and Linux. The tour's stops reach their charts by id.
- **CI**: the nightly's decisive build makes what a pull request makes, and the rest a release ships is built in
  `build (nightly)`, which informs: GitHub's missing macOS runners (12-13, 12-14) no longer turn it red. The web
  viewer is a job of its own and the action needs only it. The Rust toolchain is asked again after 30 and 90 s; apt
  is cut off only while downloading, and dpkg is finished before a try again. sonde-analysis's build script watched
  a missing path, so every `nsh test` rebuilt it (~4.5 min of a pull request's longest path); it watches the folder
  the viewer is made in. The macOS and Windows tours build once each on one runner. The welcome demo's test race is
  gone. `scripts/check.sh` says when the build folder passes 20 GB. Dependabot's #89, #90, #92, #93, #94 and thirteen
  Rust patch releases.

### 中文

同样的运行不再得出相反的判定，闭环从第一次推送就能走通，2026 年 SDK 的新默认值也读得对。只有时间变化时，只有明显超出波动才判为
`worse` 或 `better`；接近阈值的循环保持稳定；诊断不再要求无意义的修复，`verify` 按计划的节省来预测。Action 在首次推送时通过并
将其存为基线；受客户端连接池限制的运行会得到一条带设置的诊断（包括 DuckDB 2.0）。试验能分清重试是关着的还是重试配额用尽了；
存储桶的默认存储类有了名字，Intelligent-Tiering 也计入价格。耗时面板可按分组跳转，并按前缀说得更多。CI 的夜间构建只因产品而
变红。这是一个大版本：[契约](docs/contract.md#breaks)。

- 变更（不兼容）：`check` 无可检查时有独立的 `-f json` 错误码 `nothing-to-check`（原为 `usage`；仍以 64 退出），并指明
  `sonde check RUN --init`。GitHub Action 在没有基线也没有限额的首次推送时通过（给出提示），把这次运行保留为基线，仍生成报告和
  评论；37.0 在配置之前每次推送都失败。`baseline: none` 或指定的运行仍会失败；`sonde check` 本身不变。
- 变更（不兼容）：存储桶的 `GET`/`PUT ?default-storage-class` 记为 `GetBucketDefaultStorageClass`/
  `PutBucketDefaultStorageClass`（操作的 `kind`、场景的 `on`、CloudTrail 与访问日志）；37.0 记为 `ListObjects` 和 `Unknown`。
- 新增：只有时间变化时，`run --verdict`、`since.verdict` 和 `verify` 只有超出波动范围的 1.5 倍（范围来自 3 次以上运行；更少
  或只有一次运行的余量时为 3 倍）才判为 `worse` 或 `better`；其间为 `unclear`（退出码 5），并提示再运行一次（命令或工作量变了时
  则说明这一原因）。
  `since.change.noiseRuns` 给出范围来自几次运行。在本地存储上 40 次相同运行：以前 2 次误判 `worse`，现在没有。`check` 对照基线
  的 `waiting` 行只有超出余量再加一半才失败；其间通过并标为 `unclear`。
- 新增：只由运行时间得出的发现（`obs.serial`、`obs.pool`）加入迟滞：上一次运行发现的循环降到 50 毫秒仍算发现（运行头的
  `heldFindings`）；节省不足 200 毫秒的标为 `nearThreshold`。`check` 不会因接近阈值的发现而失败（`check.near`，单独一行说明），
  也不会说它已消失。它们不再计入波动范围的指纹，循环时有时无的程序也能形成波动范围。
- 新增：受客户端连接池限制的运行会说明同时多发是否做得更多（`limit.atOnce`：`rises`、`flat`、`narrow`），除 `flat` 外还给出
  如何同时发更多（`limit.fixes`）：DuckDB 2.0 的 `http_client_pool_capacity`、`async_threads` 和 `read_ahead_depth`（D-609），
  boto3 的 `max_pool_connections`、Java 的 `maxConcurrency`、JS 的 `maxSockets`、Go 的 `MaxIdleConnsPerHost`。它也是一条独立的
  诊断（`obs.pool`），计划会指向它；只有同时多发确实做得更多时才给出模型估计的节省，否则注明未知。
- 新增：试验从 user agent 读出 SDK 的重试模式（`retryMode`），并说明重试为何停止（`retriesStopped`：`off`；`quota`，突发失败
  中途耗尽了 SDK 的重试配额；`attempts`）：配额用尽的办法是让同时失败的调用少一些或改用 adaptive 模式，而不是加大尝试次数。注入
  的每个 503 SlowDown 和 429 都带 `x-amz-retry-after: 500`，结论会说出 botocore（它会按要求等待）早于此发出的重试（`retryAfterMs`、
  `retryAfterEarly`）。
- 新增：`sonde bucket size` 计入 Intelligent-Tiering 的监控费（AWS 上），并说出其中小于 128 KiB、永远不会降层的对象（`tieringSmall`）；小对象落在
  INTELLIGENT_TIERING（请求指定或存储桶默认）时，`obs.small` 会说出来。
- 新增：`check --init -f json` 给出 `maxErrors`；`max-requests` 向上取整，至少留一个请求的余量（0 个请求的基线为 0）。`verifyMissing` 说明每个没有
  `verify` 的运行的原因。用法错误都给出下一步（`hint`）。
- 新增：应用的耗时面板顶部有一条分组栏（流量、延迟、错误、位置），始终可见，点击即跳到该组；按组标题可折叠，下次仍保持折叠。
  新图表"哪些前缀何时变慢或出错？"画出每个前缀在运行中的 p95，出错和被限流的片段加圈；饱和度图圈出存储限流之处；错误图说出集中
  爆发；按下某项节省即打开对应的发现及其修复。
- 新增：应用的性能测试约束启动到首屏的时间（无头 0.4 秒），以及 100,000 个操作的运行在耗时面板静止时完全不做工作。每周一次、
  不把关的工作流用 Native Shell 的 main 运行应用的测试。
- 修复：诊断不再要求无意义的修复：其他成员修复后只剩不到 2 个请求的依次请求（读取 40 次的键改为缓存）不再作为成员，也不再说
  "把其余 1 个请求 8 个同时发送"。
- 修复：`verify` 按计划的节省预测：已修复发现的 `predicted` 是它在所属诊断 `savesMs` 中的份额，每个请求的时间只计一次（37.0
  对 108 毫秒的计划预测了 155 毫秒）；超出预测但在波动之内的节省如实说明，而不说"在预测范围内"。
- 修复：重试建议适配 2026 年的默认（botocore 1.44：standard 模式、3 次尝试、500 个令牌的配额），写明 standard 模式，尝试次数
  保持默认；只在尝试次数用尽时才提 `max_attempts`。重试后得到回答的 `ExpiredToken` 不算放弃的失败，也不是 `obs.errors` 发现。
- 修复：导入 OpenTelemetry 时，没有 HTTP 状态的 span 从 `rpc.response.status_code`/`rpc.status_code` 或 `error.type` 读状态。
  泛化的 `error.type`（`ClientError`、Java SDK v1 的 `AmazonS3Exception`）不再遮住异常事件给出的 S3 错误码：先看其类型，再看其消息。
- 修复：再次运行保存的 `verify` 会覆盖它自己的运行（打印的命令带 `--force`），不再以 64 退出。
- 修复：`share` 在页面中以 gzip 压缩嵌入运行：30 万请求的运行从 285 MB 降到 24 MB；之前分享的页面仍可打开。
- 修复（应用）：无法拆分耗时时不再显示"最慢的 5 个"条；延迟带不再因只有一两个请求的片段出现孤立尖峰；大小分桶的标签不再重叠；
  并发轴刻度为整数且间隔均匀；流向图不再把中间一列的标签压在色带上；检查器中修复的代码自动换行；窗口较矮时向下滚动会把运行标题
  收起为命令一行；只有运行有输出时才显示"输出"标签页；在 Windows 和 Linux 上，设置的页面列在左侧。巡览的各站按 id 定位图表。
- 修复（CI）：夜间的决定性构建只构建拉取请求所构建的内容，发布所需的其余部分由仅供参考的 `build (nightly)` 构建：GitHub 分配不
  到 macOS 运行器（12-13、12-14）不再让它变红。网页查看器成为独立作业，action 只依赖它。Rust 工具链在 30 秒和 90 秒后重试；apt
  只在下载阶段设超时，重试前先完成 dpkg。sonde-analysis 的构建脚本监视一个不存在的路径，导致每次 `nsh test` 都重建（拉取请求最长
  路径中约 4.5 分钟）；现在监视查看器生成所在的目录。macOS 与 Windows 的截图巡览各在一个运行器上只构建一次。欢迎页演示的测试竞态已
  修复。`scripts/check.sh` 在构建目录超过 20 GB 时提示。合入 Dependabot 的 #89、#90、#92、#93、#94 和十三个 Rust 补丁版本。

## [37.0.0] - 2026-12-13

Verdicts and findings that hold still: timing, another checkout's run or a cold start no longer moves a verdict, and
`check` gates CI out of the box. S3's GetPart, OpenTelemetry's stable RPC conventions and Delta 4's and Iceberg v3's
files are read, and the probes run on Ceph Tentacle. Charts say where a run's time went and what each fix saves, and
draw only what was measured. The app is native, quiet and fast: menus made of its commands, nothing moving at
launch, a run of 100,000 operations scrolled with less work. CI keeps its cache for pull requests and splits the
app's Linux tests in three; glibc releases build in a container. A major: [contract](docs/contract.md#breaks).

### Changed

What breaks, and why this is a major:

- **`check` gates CI out of the box.** `check --init` writes `max-requests` and `max-errors` (the run's, or its
  baseline's) beside `baseline = "auto"`, so a CI job, whose new data folder has no baseline, is still held to a
  limit. With nothing to check (`auto` with no baseline set, and no limit) `check` exits 64, naming `check --init` and
  `--baseline`, as `--baseline none` did; it, and the Action, no longer pass in silence. An empty `[check.findings]`
  knows no finding: any fails.
- **Verdicts that hold still**: a finding's count alone (more polls in as many requests) moves no verdict; `more` is
  worse and `less` better only when the run's requests moved the same way. A run of another program, or of a changed
  command (in `check` too), is `unclear`. The noise band and one run's room use `sonde.toml`'s `tolerance` wherever a
  verdict is made (`run`, `show`, `check`).
- **The run before** is the one `run --since RUN` names, else the program's newest run recorded in the same folder
  (another checkout's runs of `etl.py` are not this one's), and the noise band is that folder's. `since.previous` is
  an absolute path; `verify` names the run with `--since`.
- **Compared time** (`since.change.wallMs`, `check`'s `run.wallMs`) is from the first request to the program's end:
  an interpreter's or a hook's cold start no longer reads as the program getting slower or faster. The parts compared
  (`since.change.limit`) add up to it, and the noise band leaves out runs kept before 37.0.
- **`show -f json`**: a diagnosis always has `savesMs`, `savesCost` and `savesRequests` (0 too), and each member
  `at` (null when not known).
- **S3 GetPart** (`GET /key?part&partNumber=N&uploadId=X`, November 2026) is `GetPart`, not `ListParts`: a read whose
  bytes count as a GET's (transfer rate, price class, an upload's requests). A scenario's `on` and an SDK's
  `x-id=GetPart` name it; a HEAD is no longer paired with a GET across it (`obs.headget`).
- **`sse-c` probe**: a bucket that blocks SSE-C writes (403 while a plain write goes through; S3's default for new
  general purpose buckets since April 2026) is `skipped`, said as the bucket's setting (`BlockedEncryptionTypes` when
  readable), not an error.

And:

- **`obs.checksum`** is about uploads only (`PutObject`, `UploadPart`, `CompleteMultipartUpload`, a POST): a
  `DeleteObjects` or a bucket's configuration a store refused is not the SDK's checksum.
- **OpenTelemetry import by the stable RPC conventions** (semconv 1.39+, `OTEL_SEMCONV_STABILITY_OPT_IN=rpc`), where
  such a trace imported nothing: a span is an S3 call with `rpc.system.name` (or `rpc.system`) `aws-api` and S3 named
  by `rpc.service`, a qualified `rpc.method`, the span's name or `aws.s3.bucket`; `aws.extended_request_id` is the
  request's `x-amz-id-2`. A trace of no S3 call says how many spans it left out, and why.
- **s3a directory markers**: the finding and its fix say `fs.s3a.directory.marker.retention=keep` is the
  default from Hadoop 3.4.0.
- **`check --init` and the app's CI step** give the command as typed (`ROWS=1000` is no secret); `verify` names
  sonde by its path when `sonde` is not on `PATH`.
- **The app's menus are its commands**: a run's commands are one list for its `⋯`, the palette's "This run" and a
  new **Run** menu (Buckets' in a **Buckets** menu; behind ☰/`⋯` on Windows and Linux); every shortcut the palette
  shows is a menu item.
- **The app, native and quiet**: controls no longer shrink when pressed on the desktops, and on macOS rows do not
  light up under the pointer; the window's title is the run or bucket it shows; no menu-bar item on macOS while at
  work (the Dock shows it). Activity says "under 1 s", not "3.0 ms".
- **The app, faster**: the first runs list is read on a thread of its own while the app's script is evaluated, then
  read once per change for every view; an operation's row is formatted once, when first shown.
- **Charts**: a palette told apart under every colour blindness in light and dark (`chart-2`, `chart-3`, the outcome
  colours; throttled its own `status-throttled`; Capacity's categories four colours, not five). Cost over time stacks
  requests and bytes out only (storage, a price a month, is said). The kinds over time and the scatter share the
  pane's moment; lanes and the scatter say when they are a sample.
- **CI**: the app's Linux tests in three decisive parts side by side (`scripts/ui-tests.sh` takes the parts); the
  10 GB cache kept for what pull requests read (no nightly macOS and Windows app caches, one fuzz cache); nsh, when
  evicted, from main's artifact of the same commit; `windows-2025`; Dependabot no longer updates `fuzz/`.
- **Release builds**: the glibc CLI builds run in an Ubuntu 22.04 container on 24.04 runners (glibc 2.35 still the
  floor, checked on the binary), as ubuntu-22.04 runners end in April 2027. A failed provenance attestation is retried
  once before anything is published. Windows signing uses `azure/artifact-signing-action`.
- **Integration tests on Ceph Tentacle (20.2.5)**, from Ceph's own image (Squid is past its end of life). It passes
  conditional PUTs, completes and deletes, duplicate completes, full-object CRCs, SHA-1 and SHA-256 composites and
  presign expiry.
- **Dependencies**: rustls 0.23.49 (post-quantum key shares by default), tokio 1.54.2, aws-lc-rs 1.20.0, chrono
  0.4.46; cargo-deny 0.22.3.

### Added

- **`run --since RUN`**: the run this one is compared with (a run's file, or a name in the runs folder); not with
  `--trial`, `--fault` or `--listen` (64).
- **A run whose every request failed says why** in its limit: no such bucket (`NoSuchBucket`; on the demo store, its
  buckets named), or each request's status and code.
- **Where did the time go**, first on the Time pane: the run's time and its slowest requests', each a bar split into
  its parts (the program's own, first bytes, transfer, throttled, failed). **Compare** draws both runs' parts on one
  scale; `since.change.limit` holds them in `show -f json` and `check -f json`, when both runs' times are known.
- **What each fix saves**: a bar per diagnosis and one for all, in one measure (time, else money, else requests), a
  time held within its modelled range (a whisker).
- **More at once, more done?** A dot a slice, mean in flight against what the slice got done a second, said as rising
  or flat from about N at once. A sampled scatter rings its 400 slowest requests.
- **Probes** (54, 52 run): `mpu.get-part` (a part of an upload in progress, whole, a range, a missing part) and
  `express.rename` (RenameObject on S3 Express One Zone, and `If-None-Match: *` onto a taken key; a store that
  answers it as a plain write is unsupported). The demo store reads parts of uploads in progress and refuses a rename
  (501) where it wrote an empty object.
- **Delta and Iceberg files**: Delta's version checksums, log compaction, V2 checkpoint sidecars, catalog-managed
  tables' staged commits ("commit N staged for the catalog") and deletion vectors; Iceberg's Puffin statistics and v3
  deletion vectors. They count toward their table's format.
- **The app**: File › Close Window (⌘W, Ctrl+W); Edit › Find (⌘F: the place's filter, else the palette); a Help menu
  (the documentation, Report an Issue…; About sonde on Windows and Linux); Show in Finder / Explorer / Files for a run.
- **Tests**: a performance test of a run of 100,000 operations (`scripts/ui-tests.sh perf`);
  `scripts/lint-palette.py` (in `check.sh quick` and CI) holds every set of colours drawn together apart.

### Fixed

- **`obs.rmw`**: one writer reading twice then writing (GET, GET, PUT, one after another) is a note, not a warning for
  interleaved reads; interleaved is reads overlapping in time, a read written back twice, or a write sent before its
  read ended. A writer is its SDK by product and version, without its `m/` feature tokens; reads from two lines of
  code are not two writers.
- **`obs.serial`**: a loop already sending 8 or more at once somewhere in the run is no finding; each chain's saving
  is its own (the slowest no longer sets the others'); a place with a space in its path is one place.
- **A trial** of a program whose every key named its clean run (`clean`, by chance) refused each write under the
  fault, so a normal program broke under every scenario, sonde's doing. Its writes go through, and a note says so.
- **A read written back** (`obs.rmw`): a write with If-Match after two reads of the key no longer makes it a warning.
- **Typed commands**: one with a literal `…` of its own runs again; a failed write of `.commands.jsonl` warns and keeps
  the run; a deleted run's typed command is removed.
- **Which code sent a request**: Python's, Node's and Java's hooks walk to the program's first frame in another file
  than the client's wrapper and add it after the place (`lib/store.py:4 get < job.py:4 load_conf`); a loop within one
  file (`etl.py`'s `load()` calling `fetch()`) is still known and edited at `etl.py fetch`.
- **Wording**: "other 0 requests" is no longer said in a plan; hints never say a bare `sonde run -- cmd` (`--demo` or
  `-e NAME`); exit 5 is said one way in `--help` and the docs; the store picker no longer mentions layouts.
- **Charts**: a line over time breaks at slices with no requests (latency, the kinds over time, a trial against its
  clean run), a slice alone a dot; latency's sentence for screen readers says the stretch shown.
- **The app**: ⌘W did nothing; a hidden sidebar flashed at launch and a dragged split came back at its default width
  for a frame; a column of figures ended its title short of its figures; a run's figures line stood 4 pt to the right;
  an error toast woke the app 20 times a second until closed.
- **Flaky app tests**: the `-o follow` tests no longer wait on a background writer (one Linux UI run in five failed);
  lists are scrolled once their first row is there; waits that failed on slow macOS and Windows runners scale with
  the machine.

### 中文

不再摇摆的判定与发现：计时波动、另一个检出目录的运行或冷启动都不再改变判定，`check` 开箱即可把关 CI。sonde 能读懂 S3 的
GetPart、OpenTelemetry 的稳定 RPC 约定以及 Delta 4 与 Iceberg v3 的文件，探测在 Ceph Tentacle 上运行。图表说明运行的时间花在
哪里、每项修复能省多少，并且只画测得的内容。应用更原生、更安静、更快：菜单由命令构成，启动时界面不跳动，100,000 个操作的运行
滚动时工作更少。CI 的缓存留给拉取请求，应用的 Linux 测试拆成三部分；glibc 版本在容器中构建。这是一个大版本：
[契约](docs/contract.md#breaks)。

- 变更（不兼容）：`check` 开箱即可把关 CI。`check --init` 在 `baseline = "auto"` 旁写入 `max-requests` 和 `max-errors`（本次
  运行的，或其基线的），数据文件夹每次都是新的、没有基线的 CI 任务也受限制约束。无可检查之物（`auto` 但未设基线，且无限制）
  时 `check` 以 64 退出，并提示 `check --init` 和 `--baseline`，与 `--baseline none` 一致；它和 Action 都不再静默通过。空的
  `[check.findings]` 表示已知的发现为零：任何发现都失败。
- 变更（不兼容）：稳定的判定。只有发现的计数增减（同样多的请求里多了几次轮询）不再改变判定；只有当运行的请求同向变化时，
  `more` 才算变差、`less` 才算变好。与另一个程序的运行、或命令已改变的运行比较为 `unclear`（`check` 也是如此）。噪声带和
  单次运行的余量在所有判定处（`run`、`show`、`check`）都使用 `sonde.toml` 的 `tolerance`。
- 变更（不兼容）：“上一次运行”是 `run --since RUN` 指定的运行，否则是同一文件夹中记录的该程序最新一次运行（另一个检出目录中
  `etl.py` 的运行不算），噪声带也只取该文件夹的运行。`since.previous` 是绝对路径；`verify` 用 `--since` 指明所比较的运行。
- 变更（不兼容）：比较的时间（`since.change.wallMs`、`check` 的 `run.wallMs`）从第一个请求算到程序结束：解释器或钩子的冷启动
  不再被读成程序变慢或变快。比较的各部分（`since.change.limit`）与之相加一致，噪声区间不计 37.0 之前保存的运行。
- 变更（不兼容）：`show -f json` 中诊断总是带有 `savesMs`、`savesCost` 和 `savesRequests`（为 0 也给出），每个成员总是带有
  `at`（未知时为 null）。
- 变更（不兼容）：S3 GetPart（`GET /key?part&partNumber=N&uploadId=X`，2026 年 11 月）命名为 `GetPart`，不再是 `ListParts`：
  一次读取，其字节与 GET 一样计入（传输速率、价格类别、上传的请求）。故障场景的 `on` 和 SDK 的 `x-id=GetPart` 可以指定它；
  HEAD 不再跨过它与 GET 配对（`obs.headget`）。
- 变更（不兼容）：`sse-c` 探测：阻止 SSE-C 写入的桶（普通写入成功而 SSE-C 写入返回 403；自 2026 年 4 月起是 S3 新通用桶的默认
  设置）判为 `skipped`，说明是桶的设置（可读取时由 `BlockedEncryptionTypes` 确认），而不是错误。
- 变更：`obs.checksum` 只针对上传（`PutObject`、`UploadPart`、`CompleteMultipartUpload`、POST）：存储拒绝的 `DeleteObjects` 或
  存储桶配置不是 SDK 的校验和。
- 变更：按稳定 RPC 约定导入 OpenTelemetry（semconv 1.39+，`OTEL_SEMCONV_STABILITY_OPT_IN=rpc`），以前这样的 trace 什么也导入
  不了：`rpc.system.name`（或 `rpc.system`）为 `aws-api`，并由 `rpc.service`、限定的 `rpc.method`、span 名称或 `aws.s3.bucket`
  指明 S3 的 span 是一次 S3 调用；`aws.extended_request_id` 即请求的 `x-amz-id-2`。没有任何 S3 调用的 trace 会说明略过了多少个
  span 及原因。
- 变更：s3a 目录标记的发现及其修复说明 `fs.s3a.directory.marker.retention=keep` 是 Hadoop 3.4.0 起
  的默认值。
- 变更：`check --init` 和应用的 CI 步骤按输入的原样给出命令（`ROWS=1000` 不是机密）；`sonde` 不在 `PATH` 上时，`verify` 以其路径
  指明 sonde。
- 变更（应用）：菜单即命令：运行的命令是同一份列表，用于其 `⋯`、命令面板的“此运行”和新增的**运行**菜单（桶的命令在**桶**菜单中；
  在 Windows 和 Linux 上在 ☰/`⋯` 之后）；命令面板显示的每个快捷键都是菜单项。
- 变更（应用）：更原生、更安静：桌面上的控件按下时不再缩小，在 macOS 上行不再随指针悬停而高亮；窗口标题是所显示的运行或桶；
  在 macOS 上工作时不再在菜单栏显示图标（程序坞已显示）。“活动”中显示“不到 1 秒”，而不是“3.0 ms”。
- 变更（应用）：更快：首次的运行列表在应用脚本求值的同时于单独的线程中读取，之后每次变化只读一次、所有视图共用；操作的行在首次
  显示时只格式化一次。
- 变更（图表）：调色板在浅色与深色下对各类色盲都可区分（`chart-2`、`chart-3`、结果颜色；被限流有自己的 `status-throttled`；
  容量的类别用四种颜色而非五种）。费用随时间只堆叠请求与流出字节（存储是每月价格，另行说明）。按类型随时间图与散点图共享面板的
  同一时刻；泳道图与散点图在抽样时会说明。
- 变更（CI）：应用的 Linux 测试拆成三个并行的决定性部分（`scripts/ui-tests.sh` 可指定部分）；10 GB 缓存留给拉取请求要读取的内容
  （夜间不再保存 macOS 和 Windows 应用缓存，模糊测试只用一个缓存）；nsh 缓存被清出时取 main 对同一提交保留的制品；
  `windows-2025`；Dependabot 不再更新 `fuzz/`。
- 变更（发布构建）：glibc 版 CLI 在 Ubuntu 24.04 运行器上的 Ubuntu 22.04 容器内构建（glibc 2.35 仍是下限，按二进制检查），因为
  ubuntu-22.04 运行器于 2027 年 4 月停用。来源证明失败时在发布任何文件之前重试一次。Windows 签名改用
  `azure/artifact-signing-action`。
- 变更（集成测试）：Ceph 改用 Tentacle（20.2.5），取自 Ceph 官方镜像（Squid 已过支持期限）。它通过条件 PUT、完成与删除、重复
  完成、整对象 CRC、SHA-1 与 SHA-256 组合校验和以及预签名过期。
- 变更（依赖）：rustls 0.23.49（默认发送后量子密钥份额）、tokio 1.54.2、aws-lc-rs 1.20.0、chrono 0.4.46；cargo-deny 0.22.3。
- 新增：`run --since RUN`：本次运行与之比较的运行（运行文件，或运行文件夹中的名称）；不能与 `--trial`、`--fault` 或 `--listen`
  同用（64）。
- 新增：所有请求都失败的运行会在其限制中说明原因：存储桶不存在（`NoSuchBucket`；在演示存储上列出其存储桶），或各请求的状态和
  代码。
- 新增（图表）：**时间花在哪里**，位于「时间」面板之首：运行的时间和最慢请求的时间各为一条横条，分为各部分（程序自身、首字节、
  传输、被限流、失败）。**对比**在同一刻度上画出两次运行的各部分；`show -f json` 与 `check -f json` 的 `since.change.limit`
  在两次运行时间均已知时给出它们。
- 新增（图表）：**每项修复能省多少**：每个诊断一条，另加「全部」一条，用同一种度量（时间，否则金额，再否则请求数），时间不超出其
  模拟范围（须线）。
- 新增（图表）：**同时更多，做得更多吗？** 每个时间片一个点：平均在途请求数对应每秒完成量，说明随并发上升，或从约 N 个同时起
  持平。抽样的散点图圈出最慢的 400 个请求。
- 新增：探测（共 54 个，运行 52 个）：`mpu.get-part`（进行中上传的一个分片：整个、一段范围、不存在的分片）和 `express.rename`
  （S3 Express One Zone 上的 RenameObject，以及带 `If-None-Match: *` 重命名到已被占用的键；把它当作普通写入的存储判为不支持）。
  演示存储可读取进行中上传的分片，并拒绝重命名（501），而不是像以前那样写出空对象。
- 新增：Delta 和 Iceberg 文件：Delta 的版本校验文件、日志压缩、V2 checkpoint 的 sidecar、由目录管理的表暂存的提交（“提交 N 已
  暂存，等待目录接受”）和删除向量；Iceberg 的 Puffin 统计文件和 v3 删除向量。它们计入所属表的格式。
- 新增（应用）：文件 › 关闭窗口（⌘W、Ctrl+W）；编辑 › 查找（⌘F：所在位置的筛选，否则命令面板）；帮助菜单（文档、报告问题…；
  Windows 和 Linux 上的关于 sonde）；运行的“在访达/资源管理器/文件管理器中显示”。
- 新增（测试）：100,000 个操作的运行的性能测试（`scripts/ui-tests.sh perf`）；`scripts/lint-palette.py`（纳入 `check.sh quick`
  与 CI）检查每组同时绘制的颜色可区分。
- 修复：`obs.rmw`：同一写入方先读两次再写（GET、GET、PUT，依次进行）是提示，不再是交错读取的警告；交错指时间上重叠的读取、同一次
  读取被写回两次，或在读取结束前发出的写入。写入方按 SDK 的产品和版本识别，不含其 `m/` 特性标记；来自两行代码的读取不算两个
  写入方。
- 修复：`obs.serial`：运行中某处已同时发出 8 个或更多请求的循环不再是发现；每条链的节省单独计算（最慢的链不再决定其他链的）；
  路径中带空格的位置是同一个位置。
- 修复：试验：程序写入的每个键都带有其干净运行的名称（碰巧为 `clean`）时，故障下的每次写入都被拒绝，正常程序在每个场景下都会
  出错，这是 sonde 造成的。现在其写入照常进行，并给出提示。
- 修复：输入的命令：本身带有 `…` 字面量的命令可以再次运行；写入 `.commands.jsonl` 失败时给出警告并保留运行；已删除运行的输入
  命令会被移除。
- 修复：读后写回（`obs.rmw`）：对同一键两次读取后带 If-Match 的写入，不再使其成为警告。
- 修复：哪段代码发出了请求：Python、Node 和 Java 的钩子走到客户端封装所在文件之外的第一帧程序代码，因此辅助模块（封装 boto3 的
  `storage.py`）在位置之后附上调用者的行；同一文件内的循环（`etl.py` 中 `load()` 调用 `fetch()`）仍以 `etl.py fetch` 识别和修改。
- 修复（措辞）：计划中不再出现“其他 0 个请求”；提示不再给出裸的 `sonde run -- cmd`（而是 `--demo` 或 `-e NAME`）；退出码 5 在
  `--help` 和文档中说法一致；存储选择器不再提及布局。
- 修复（图表）：随时间的折线在没有请求的时间片处断开（延迟、按类型随时间、试验对比干净运行），单独的时间片画成一个点；延迟图给
  屏幕阅读器的句子说明所显示的区间。
- 修复（应用）：⌘W 没有作用；启动时隐藏的侧栏会短暂出现，拖动过的分栏会以默认宽度显示一帧；数字列的标题比数字的末端短；运行的
  数字行向右偏了 4 pt；错误提示会让应用每秒唤醒 20 次，直到关闭它。
- 修复：不稳定的应用测试：`-o follow` 测试不再等待后台写入进程（此前每五次 Linux UI 运行就有一次失败）；列表出现第一行后才滚动；
  在较慢的 macOS 和 Windows 运行器上失败过的等待随机器放宽。

## [36.0.0] - 2026-12-11

Answers that cannot mislead: what sonde says of a run, and exits with, is what the run shows. A lean agent contract
(`show -f json` holds what an agent acts on, errors as JSON, a complete `verify`), `sonde layout` removed, and CI
where screenshots record but do not gate. A major: [contract](docs/contract.md#versions).

### Changed

What breaks, and why this is a major:

- **`run --verdict`** exits 6 when the program failed (`verdict: none, the program failed (exit N)`), not the
  program's own status, which read as a verdict (1 worse, 3 the same, 5 not told). `show -f json` gains
  `run.exitCode` and `run.empty`.
- **`run --verdict`**: a finding fixed while the run got slower past what one run before can tell from noise is
  `unclear` (5), said why, no longer `better` (0); slower with nothing fixed is `worse`. On a program's second run,
  with no noise band yet, the time is judged against the room `check` allows one run (10% and 50 ms), and the
  calibration says so (`provisional`, never `unknown`).
- **Requests one after another** (`obs.serial`) are one finding a loop (identity rules 7): a line of code and a shape
  of key, known by the shape, what it asks and the file and function, not the line an edit above moves
  (`obs.serial|b/in/{n}.json|read|job.py load`). Requests of other lines in the same chain (a manifest, a pointer
  followed, a read written back) are no longer said to go at once with them, and fixing one loop reads fixed. A HEAD
  paired with its GET goes with HEAD before GET. Loops that each save under 100 ms but together save it are each
  said.
- **For agents, `show -f json` is a quarter of the size**: what an agent acts on (`run`, `summary`, `limit`,
  `diagnoses` with each member's `at` and `fix`, `since`, `verify`, `trials`); timings, cost, signals and the rest
  with `--all`. A diagnosis no longer repeats its first member's `at` and `fix`. One line when stdout is not a
  terminal. One rule, said in the help, `llms.txt` and `docs/agents.md`: make every member's fix of `diagnoses[0]`.
- **Errors as JSON**: with `-f json`, a failed command writes `{"error": {"code", "message", "hint"}}` on stdout with
  its exit code ([error](docs/schemas/error.schema.json)); one cut short mid-document (`show --requests`) says it on
  stderr and by its exit code alone.
- **`run` from a script names its store**: with no endpoint configured or given and no terminal, it is refused (64),
  naming `--demo`, `-e NAME` and `--url URL`, unless `AWS_ENDPOINT_URL` or `AWS_ENDPOINT_URL_S3` names it; at a
  terminal it still goes where an AWS SDK would.
- **`check -f json` compares as `show` does**: `since` is `show`'s comparison object (`verdict`: better, same, worse
  or unclear; `change`; `findings`), what `since` was (past the baseline since which run) is `pastSince`, and
  `check.verdicts` is `check.rows`. Its `verdict` sentence, top-level `change` and `check.newWarnings` are gone.

And:

- **`verify` is complete**: it has `--verdict`, and `--data-dir`/`--config-dir` when not the platform's. When there
  is no run before, `sinceMissing` (and `run`'s text) says why: `no run before of this program in <runs folder>`.
- **The run before is found beside a run written with `-o`**, when the data directory has none.
- **A run's command is kept with its secrets hidden**, as `share` hides them. `verify`, the app's Run again and a
  trial run it as typed, which only the machine that recorded it keeps; a run from elsewhere whose command hides a
  value is not run again (`verifyMissing` says why).
- **A read written back** (`obs.rmw`) by one writer one at a time is a note, said as safe while nothing else writes
  it; two writers, or reads and writes of it interleaved (a read while another waits for its write, as threads of
  one program do), a warning as before. `CompleteMultipartUpload` and `CopyObject` count as write-backs.
- **Where to edit**: the caller hooks (Python, Node.js, Java) add the caller of a wrapper in another file
  (`lib/store.py:4 get < job.py:4 load_conf`); findings of requests made again and again name that line first, the
  wrapper after. A Java frame's file is found under the build's sources (`src/main/java`, …), the folders walked once. Node.js frames of an
  `async` module body (`at async file:///…`) read as the file and line.
- **S3's read rate per prefix is 11,000 a second** (was 5,500), as S3 raised it in November 2026: the busy-prefix
  finding, the headroom, the `s3-limits` scenario and the app's prefix chart are held to it.
- **The docs**: `docs/agents.md` is the front door (the loop, the fields, the exit codes), `docs/cli.md` the
  reference, in short sentences; how the figures are reckoned is in `docs/dev/architecture.md`.
- **CI: releasing is a promotion**: a release takes CI's run of its commit once its decisive jobs are green, is
  refused at once naming a red one, and waits at most an hour, never for informational jobs. The decisive set is
  defined once, in `decisive.needs` in `ci.yml`.
- **CI: screenshots no longer gate a merge**: the tour is a record (Linux on main, every platform nightly) with a
  change report. New layout tests hold every tour stop, wide and narrow, in English and Chinese: nothing past the
  window, no cut text, no overlapping buttons, charts with room.
- **CI**: the advisory database, Maven Central and MinIO checks run nightly; macOS and Windows unit tests run on main
  and nightly. `scripts/check.sh quick|app|full` runs the checks in one command.

### Added

- **A checksum a store refuses** (`obs.checksum`, a warning): uploads a store that is not AWS refused (400 about the
  checksum by its code or message, or 501) for the checksum a 2025-on AWS SDK adds unasked, with the fix for each SDK (`when_required`, or
  `AWS_REQUEST_CHECKSUM_CALCULATION=when_required`). The fix loop's `sdkChanged` said it only against a run before.
- **An agent skill**: `.agents/skills/sonde/SKILL.md`, the loop in one page.

### Removed

- **`sonde layout` and Buckets' Layouts section** (`nav.layouts`, `layouts.*`, `runs.openLayout`,
  `runs.layoutRootNotFound`, `du.objects`), with the decoders of SlateDB, Iceberg, lakeFS and Woodpecker layouts
  and the write cadence of a prefix (`core.slate.*`, `core.iceberg.*`, `core.lakefs.*`, `core.wp.*`,
  `core.cadence.*`, their `core.fact.*`, `core.job.layout`, `core.job.layoutDetect`, `core.decode.failed`,
  `core.headline.errors`, `core.listing.cut`, `core.progress.listed`, `core.read.failed`,
  `core.referenced.missing`, `core.unexpected.object`), the demo store's `demo-layouts` bucket and
  `layout.schema.json`. A run still recognises the commits of Iceberg, Delta, SlateDB, Lance and the other table
  formats it reads. sonde is about what a program does to a store; what a table holds is its own tools' job.
- **`check --max-requests`, `--max-waiting`, `--max-errors`, `--max-transfer` and `--tolerance`**: the budget is
  `sonde.toml`'s `[check]` (`check --init` writes it). The Action's `check-args` takes the other flags.
- **`show --app`**: the app opens a run from its list, a drop, the system's Open and `sonde://` links.
- **`run --same-place`**: a trial whose runs would write to one place runs, warned, not refused (77).

### Fixed

- **Each request gone is credited once**: a key read again and HEAD before GET no longer both claim its HEADs
  (98 + 50 for 99 gone); a finding less is credited its share of the run's time, not the whole drop.
- **A saving is within its replayed range** (`savesMs` within `simulated`), of a finding and of a diagnosis.
- **Wording**: HEAD before GET of one object says the object; a key read and checked with HEAD says each
  (`read 8 times and checked with HEAD 4 times`). A diagnosis groups findings only when they share a line of code
  where the lines are known.
- **Fix snippets compile**: JavaScript fixes carry their imports and no `p-limit`; `obs.connections` has fixes for
  Java, Go, JavaScript and Rust.
- **A million requests within their memory again**: 36.0's `obs.rmw` and `obs.serial` had taken the peak to 400 MiB;
  now 352 MiB.
- **`show.schema.json`**: a step's `format` names every table format sonde reads (Delta, Lance, Hudi, Paimon too).
- **The help and the docs agree with the binary**: `run --verdict`'s help names exit 6, `show`'s default run is never
  another folder's, and the docs drop `--same-place`, `check`'s budget flags and the trial's `verdict` field.

### 中文

不会误导的答案：sonde 对一次运行的说法和退出码，只是运行所显示的。精简的智能体契约（`show -f json` 只含智能体据以行动的内容，
错误以 JSON 给出，`verify` 完整可用），移除 `sonde layout`，CI 中截图只作记录、不阻止合并。这是一个大版本：
[契约](docs/contract.md#versions)。

- 变更（不兼容，`run --verdict`）：程序失败时退出码为 6（`verdict: none, the program failed (exit N)`），不再沿用程序自己的退出码
  （它会被读成判定：1 更差、3 相同、5 无法判断）。`show -f json` 新增 `run.exitCode` 与 `run.empty`。
- 变更（不兼容，`run --verdict`）：修复了某项发现、但运行变慢且超出上一次运行所能区分的噪声时，判定为 `unclear`（5）并说明原因，
  不再是 `better`（0）；没有修复任何发现却变慢则为 `worse`。程序的第二次运行尚无噪声带时，以 `check` 对单次运行的余量（10% 加
  50 ms）判断耗时，校准结果标明这一点（`provisional`，不再出现 `unknown`）。
- 变更（不兼容）：逐个发出的请求（`obs.serial`）按循环各成一项发现（标识规则 7）：同一行代码、同一种键形；标识由键形、
  读或写以及所在文件与函数组成，不含行号（上方的修改会移动行号）（`obs.serial|b/in/{n}.json|read|job.py load`）。同一串请求中其他代码行的请求（清单、逐个跟随的指针、读后写回）不再被说成可以与之同时发出；
  修好一个循环即显示为已修复。与 GET 配对的 HEAD 归入“先 HEAD 后 GET”。每个循环节省不足 100 ms、但合起来达到的，各自列出。
- 变更（不兼容，面向智能体）：`show -f json` 缩小到原来的四分之一：只含智能体要据以行动的内容（`run`、`summary`、`limit`、带每个
  成员 `at` 与 `fix` 的 `diagnoses`、`since`、`verify`、`trials`）；耗时、费用、信号等其余内容需加 `--all`。诊断不再重复其首个
  成员的 `at` 与 `fix`。标准输出不是终端时输出为一行。帮助、`llms.txt` 与 `docs/agents.md` 只说一条规则：完成 `diagnoses[0]`
  每个成员的修复。
- 变更（不兼容）：带 `-f json` 的命令失败时，在标准输出写出 `{"error": {"code", "message", "hint"}}`，退出码不变；
  文档已写出一部分时中断（`show --requests`），只在标准错误和退出码中说明。
- 变更（不兼容）：从脚本运行 `run`（没有终端）且未配置或指定端点时拒绝执行（64），并列出 `--demo`、`-e NAME` 与 `--url URL`，
  除非 `AWS_ENDPOINT_URL` 或 `AWS_ENDPOINT_URL_S3` 指明了存储；在终端中仍按 AWS SDK 的默认方式连接。
- 变更（不兼容）：`check -f json` 与 `show` 用同一种比较：`since` 即 `show` 的比较对象（`verdict`：better、same、worse 或
  unclear；`change`；`findings`），原来的 `since`（自哪次运行起超出基线）改名 `pastSince`，`check.verdicts` 改名 `check.rows`；
  去掉 `verdict` 句子、顶层的 `change` 和 `check.newWarnings`。
- 变更：`verify` 完整可用：带 `--verdict`，数据目录或配置目录不是平台默认时带上 `--data-dir`/`--config-dir`。没有上一次运行时，
  `sinceMissing`（以及 `run` 的文本）说明原因：`no run before of this program in <runs folder>`。
- 变更：数据目录中没有上一次运行时，到 `-o` 写出的运行旁边查找。
- 变更：运行中保存的命令隐去其中的密钥，与 `share` 相同。`verify`、应用的“再次运行”和试验按原样输入的命令运行，它只保存在录制
  该运行的机器上；来自别处且命令中有隐去值的运行不会再次运行（`verifyMissing` 说明原因）。
- 变更：单一写入者逐次读后写回（`obs.rmw`）改为提示，说明在没有其他写入者时是安全的；两个写入者或读写交错（一次读取时另一次读取仍在等待写回，如同一程序的多个线程）时仍为警告。
  `CompleteMultipartUpload` 与 `CopyObject` 也算写回。
- 变更（要改的位置）：调用位置钩子（Python、Node.js、Java）在包装函数位于另一文件时，同时记下其调用者
  （`lib/store.py:4 get < job.py:4 load_conf`）；反复发出请求的发现先列这一行，再列包装函数。Java 栈帧的文件会在构建的源码目录
  （`src/main/java` 等）中查找，目录只遍历一次。Node.js 中 `async` 模块主体的栈帧（`at async file:///…`）读作文件与行号。
- 变更：S3 每个前缀的读取速率改为每秒 11,000 次（原为 5,500），与 S3 在 2026 年 11 月的提升一致：繁忙前缀的发现、余量、
  `s3-limits` 场景和应用的前缀图都按此计算。
- 变更（文档）：`docs/agents.md` 是入口（修复循环、字段、退出码），`docs/cli.md` 是参考，句子简短；数字如何计算写在
  `docs/dev/architecture.md`。
- 变更（CI）：发布即晋升：CI 对该提交的运行中决定性任务全部通过即可发布，有失败则立即拒绝并列出任务名，最多等待一小时，从不等待
  信息性任务。决定性任务只在 `ci.yml` 的 `decisive.needs` 中定义。
- 变更（CI）：截图不再阻止合并：巡览只作记录（main 上跑 Linux，夜间跑全部平台），附变化报告。新增布局测试，在宽窗口和最小窗口、
  中英文下检查巡览的每一站：不超出窗口、文字不被截断、按钮不重叠、图表有绘制空间。
- 变更（CI）：漏洞公告库、Maven Central 和 MinIO 的检查改为夜间运行；macOS 和 Windows 单元测试在 main 推送和夜间运行。
  `scripts/check.sh quick|app|full` 一条命令完成检查。
- 新增：发现“存储拒绝校验和”（`obs.checksum`，警告）：不是 AWS 的存储拒绝了 2025 年起的 AWS SDK 自动附加校验和的上传（其代码或消息与校验和
  有关的 400，或 501），并给出各 SDK 的修复（`when_required`，或 `AWS_REQUEST_CHECKSUM_CALCULATION=when_required`）。此前只有修复
  循环的 `sdkChanged` 在与上一次运行比较时提到。
- 新增：智能体技能文件 `.agents/skills/sonde/SKILL.md`，一页说明修复循环。
- 移除：`sonde layout` 与存储桶的“布局”一节（`nav.layouts`、`layouts.*` 等），连同 SlateDB、Iceberg、lakeFS、Woodpecker 布局的
  解码器、前缀的写入节奏、演示存储的 `demo-layouts` 存储桶和 `layout.schema.json`。运行仍能认出 Iceberg、Delta、SlateDB、Lance
  等表格式的提交。sonde 关注程序对存储做了什么；表里有什么是表自己的工具的事。
- 移除：`check --max-requests`、`--max-waiting`、`--max-errors`、`--max-transfer` 和 `--tolerance`：预算只写在 `sonde.toml` 的
  `[check]` 中（`check --init` 会写出）。Action 的 `check-args` 只接受其余标志。
- 移除：`show --app`：应用从运行列表、拖放、系统的“打开”和 `sonde://` 链接打开运行。
- 移除：`run --same-place`：各次运行会写到同一处的试验照常运行并给出警告，不再拒绝（77）。
- 修复：每个省去的请求只记给一项发现：反复读取的键与先 HEAD 后 GET 不再同时认领其 HEAD（省去 99 个却记为 98 + 50）；减少的
  发现只记其应得的一份运行时间，而非全部降幅。
- 修复：节省（`savesMs`）不超出其回放范围（`simulated`），发现与诊断皆然。
- 修复（措辞）：同一对象的先 HEAD 后 GET 直接说出该对象；既被读取又被 HEAD 检查的键分别说明次数。诊断只在已知代码行且发现共享
  某一行时才合并。
- 修复：修复代码片段可以编译：JavaScript 片段带上所需的 import，不再使用 `p-limit`；`obs.connections` 新增 Java、Go、JavaScript 与
  Rust 的修复。
- 修复：一百万个请求重新回到内存预算之内：36.0 的 `obs.rmw` 与 `obs.serial` 曾使峰值达到 400 MiB，现为 352 MiB。
- 修复：`show.schema.json` 中步骤的 `format` 列出 sonde 读取的所有表格式（也包括 Delta、Lance、Hudi、Paimon）。
- 修复：帮助与文档和程序一致：`run --verdict` 的帮助写明退出码 6，`show` 的默认运行从不取其他文件夹的，文档去掉 `--same-place`、
  `check` 的预算标志和试验的 `verdict` 字段。

## [35.1.0] - 2026-12-09

Fixes from the review of 35.0.1, every dependency at its newest (Native Shell 0.9.0; TLS by aws-lc-rs, post-quantum
where the store offers it). `check --init -f json` gains `overBaseline`; nothing else in the contract changes.

### Fixed

- **No-delete**: a request of several subresources (`PUT /b/k?acl&renameObject`) on an object the run made is
  refused, as on any other: it is no longer let through as the run's own write.
- **Passwords and keys**: a run keeps its endpoint's URL without the password (`https://me@host`); `check` says a
  baseline's URL, and `check --init` and `verify` the store, without user, password or query; `share` scrubs the
  URL of a run recorded before. A refusal names another access key masked (`AKIA…67`).
- **`share -o`** writes the page with a file's usual permissions again (the umask's; a file written over keeps
  its own), not 0600.
- **A setting's fix** is never written through a link that leads out of its folder: no edit is offered, and one
  asked for is refused.
- **`import` of an OpenTelemetry trace** keeps each span's service and region however many spans come before
  their resource (past 65,536 they wait in a file beside the import, not in memory).
- **The demo store** answers a PUT over 64 MiB with S3's `EntityTooLarge` (400), not a dropped connection.
- **`check --init`**: of a proxy left listening (`run --listen`, now recorded in the folder it was started in),
  it writes a file `check` applies, with no `baseline = "auto"`; a run over its program's baseline is said to fail
  the file, as `check` will (`overBaseline`); a budget flag or `--baseline` with it is refused (64) rather than
  left out of the file. `--set-baseline` fetches no baseline first.
- **`layout -f json`** says the state at `--at` (its `snapshots`), as text does.
- **`run --listen`** runs until Ctrl-C where no signal can be listened for (it stopped at once).
- **`abort-uploads --yes`** says on stderr when the uploads could not be listed again.
- **Windows**: Stop and quit in the app end the program and every process it started, and the run is marked
  stopped (portable-pty reported the kill failed when it worked); `sonde run` ends a trial's program's tree too.
- **Docs**: the exit codes 35.0.1 changed are named and tested; `check -f json`'s `programNamed` and `verify`
  are listed.
- **The Action edits its own comment whatever its token**: with a personal or an app's token (`github-token`) every
  push wrote a new comment; the comment edited is now the token's own account's (the workflow's token:
  `github-actions[bot]`'s; a personal token: its user's; an app's: its bot's), never another person's.
- **The Action at a commit installs its own version** (`uses: hxddh/sonde@<sha>`: the release its `Cargo.toml` says,
  no longer the newest of its major); at a branch, the newest of its major as before.
- **The Action's token reaches neither `setup` nor the merge-base's program**, as the recorded program never had it;
  and the Action no longer needs `jq` on the runner.
- A run another program writes with `-o` is read again until the version on disk is shown: a reading that gave the
  version before no longer stopped the follow for good, and one that cannot be read says so, with its Reload.
- A run read again in place lets go of the finding, operation, request or stretch chosen in the version before,
  which would have pointed at something else.
- A run's view is never given a version older than what it read from a file written again meanwhile.
- History offers "Show code change" only between runs recorded on this machine (an imported run's did nothing).
- A table column a narrow window had no room for (Buckets' objects, a run's operations) comes back at the width it was
  dragged to, not its own.
- A file dropped on Windows (`file:///C:/…`, or `file://C:/…`) opens as a local path.
- On Linux, Settings and a run's window are laid out at their own size as they open, not at the main window's
  (Native Shell 0.9.0 left their buttons out of the window until it was resized).

### Changed

- The app is built on Native Shell 0.9.0 (was 0.7.2); a menu button and the import's list say to a screen reader
  that they open a menu or are open.
- A table's figures (sizes, durations, counts, times) are even on every platform, so a column of them lines up.
- **Linux**: the main window has no hidden field for the keyboard to rest in (Native Shell 0.9.0 no longer hands a
  field the focus): Tab no longer stops on it.
- **Known**: a mouse wheel over a table (the Time pane's answers, prefixes and kinds) scrolls neither the table nor the
  pane around it: Native Shell 0.9's tables keep a wheel they cannot use. The pane scrolls with the pointer beside the
  table, or by its scroll bar ([docs/dev/nsh-issues.md](docs/dev/nsh-issues.md)).
- **Dependencies**: serde_json 1.0.157 (RUSTSEC-2026-0649, -0650, -0659), hyper 1.13.1, http 1.6, rustls 0.23.48 (a record
  past its cipher's limit is an error), rcgen 0.14.12, serde 1.0.230 and other patches; the SDKs the smoke programs and the
  fix check pin: boto3 1.44.21, JavaScript 3.1187.0, Go (aws-sdk-go-v2 1.49.1, S3 1.117.2), Java 2.60.2; SlateDB 0.18.1
  for its fixtures' generator.
- **TLS**: sonde's connections and the proxy's use aws-lc-rs in place of ring, so a store that offers post-quantum key
  exchange (X25519MLKEM768) is reached with it; others as before.
- **CI**: the tour's pictures are compared with this repository's own green runs only, never a pull request's; an
  approved screen the tour did not take fails the check; the macOS and Windows tours start from a saved build.
- **CI**: the nightly 100,000-row test holds its scroll to the work it does (commits, layouts, texts measured), the same
  on every machine, not only to its time.

### 中文

- 修复（不删除策略）：对运行自己创建的对象发出多子资源请求（如 `PUT /b/k?acl&renameObject`）同样被拒绝，不再当作运行自身的写入放行。
- 修复（密码与密钥）：运行只保存去掉密码的端点 URL（`https://me@host`）；`check` 显示基线 URL、`check --init` 与 `verify` 显示存储时均去掉用户、密码与查询参数；`share` 会清理旧运行中的 URL。拒绝消息中的其他访问密钥 ID 改为掩码显示（`AKIA…67`）。
- 修复：`share -o` 写出的页面恢复普通权限（遵循 umask；覆盖已有文件时保留其权限），不再是 0600。
- 修复：设置修复从不经由指向文件夹之外的链接写入：不提供该编辑，强制请求则被拒绝。
- 修复：`import` OpenTelemetry 追踪时，无论资源之前有多少 span，每个 span 都保留其服务与区域（超过 65,536 个时暂存于导入旁的文件，而非内存）。
- 修复：演示存储对超过 64 MiB 的 PUT 返回 S3 的 `EntityTooLarge`（400），不再直接断开连接。
- 修复（`check --init`）：对监听中的代理（`run --listen`，现记录其启动所在文件夹）写出 `check` 会应用的文件，且不含 `baseline = "auto"`；运行超出其程序基线时如实说明该文件不通过，与 `check` 一致（`overBaseline`）；同时给出预算参数或 `--baseline` 时拒绝（64），而不是不写入文件。`--set-baseline` 不再先下载基线。
- 修复：`layout -f json` 按 `--at` 给出该时刻的状态（`snapshots`），与文本输出一致。
- 修复：无法监听信号时，`run --listen` 运行到 Ctrl-C 为止（此前会立即停止）。
- 修复：`abort-uploads --yes` 无法再次列出上传时在 stderr 说明。
- 修复（Windows）：应用中的停止与退出会结束程序及其启动的所有进程，并将运行标记为已停止（portable-pty 在终止成功时报告失败）；`sonde run` 同样结束试验程序的进程树。
- 文档：列出并测试 35.0.1 变更的退出码；补充 `check -f json` 的 `programNamed` 与 `verify`。
- 修复：Action 无论用哪种令牌都编辑自己的评论：此前用个人令牌或应用令牌（`github-token`）时每次推送都会新写一条评论；现在只编辑令牌
  自身账号的评论（工作流令牌为 `github-actions[bot]`，个人令牌为其用户，应用令牌为其机器人），绝不编辑他人的评论。
- 修复：以提交引用的 Action（`uses: hxddh/sonde@<sha>`）安装其 `Cargo.toml` 所写的那个版本，不再安装该主版本的最新版；以分支引用时
  仍安装该主版本的最新版。
- 修复：Action 的令牌不再传给 `setup` 和合并基点上运行的程序（与被记录的程序一样）；Action 也不再需要运行器上有 `jq`。
- 变更：依赖：serde_json 1.0.157（RUSTSEC-2026-0649、-0650、-0659）、hyper 1.13.1、http 1.6、rustls 0.23.48（记录超出其密码套件的限制时报错）、
  rcgen 0.14.12、serde 1.0.230 及其他补丁版本；冒烟程序与修复检查固定的 SDK：boto3 1.44.21、JavaScript 3.1187.0、Go（aws-sdk-go-v2
  1.49.1、S3 1.117.2）、Java 2.60.2；夹具生成器使用 SlateDB 0.18.1。
- 变更：TLS：sonde 的连接与代理改用 aws-lc-rs 取代 ring，存储支持后量子密钥交换（X25519MLKEM768）时即用它连接；其他存储照旧。
- 变更：CI：导览截图只与本仓库自己的成功运行比较，绝不与拉取请求的运行比较；已批准的界面若导览未截取则检查失败；macOS 与 Windows 的导览
  从已保存的构建开始。
- 变更：CI：每晚的十万行测试除耗时外，还以滚动所做的工作量（提交、布局、文字测量次数）为限，这些数字在任何机器上都相同。
- 变更：应用改为基于 Native Shell 0.9.0（原为 0.7.2）；菜单按钮和导入列表会告诉读屏软件它们会打开菜单或已展开。
- 变更：表格中的数字（大小、耗时、数量、时间）在所有平台上等宽，同一列的数字上下对齐。
- 变更（Linux）：主窗口不再有供键盘停留的隐藏输入框（Native Shell 0.9.0 不再自行把焦点交给输入框），Tab 不再停在它上面。
- 已知问题：鼠标滚轮停在表格（“时间”面板的回应、前缀和请求类型表）上时，表格和外面的面板都不滚动：Native Shell 0.9 的表格会留住它用不上的滚轮。把指针移到表格旁边或拖动滚动条即可滚动面板。
- 修复：另一个程序用 `-o` 写入的运行会一直重新读取，直到显示磁盘上的版本：读到旧版本的读取不再让跟随永久停止，
  无法读取时会说明，并提供“重新读取”。
- 修复：原地重新读取运行后，会放开在旧版本中按位置选中的发现、操作、请求或时间段，以免指向别的内容。
- 修复：文件在读取期间被重新写入时，运行视图不会再带上比所读内容更旧的版本。
- 修复：“历史”只在本机录制的运行之间提供“查看代码变更”（导入的运行点了没有反应）。
- 修复：窗口变窄时放不下的表格列（桶中的对象、运行的操作）恢复显示时保持用户拖动后的宽度，而不是回到默认宽度。
- 修复：在 Windows 上拖入的文件（`file:///C:/…` 或 `file://C:/…`）按本地路径打开。
- 修复：在 Linux 上，“设置”窗口和运行窗口打开时按自身大小排版，而不是按主窗口的大小（Native Shell 0.9.0 下，窗口未调整大小前其按钮会落在窗口外）。

## [35.0.1] - 2026-12-06

Security, correctness, concurrency and supply-chain hardening across the proxy, analysis engine, decoders, CLI, desktop
app, GitHub Action and release pipeline. No schema or contract change.

### Fixed

- **Proxy `no-delete` and protocol hardening**:
  - `x-id` query markers can no longer classify a request across incompatible HTTP methods (blocking `GET ?x-id=PutObject`
    from registering a pre-existing key as created by the run); `Made::object` only records `PUT`/`POST` writes.
  - Non-read requests carrying multiple S3 subresources (such as `?cors&publicAccessBlock`, `?tagging&renameObject`,
    `?tagging&legal-hold`, `?uploads&delete`) and duplicate `uploadId`/`versionId` delete parameters are refused under
    `no-delete`.
  - SigV2 admission rejects unsigned non-V2 subresources; invalid bucket host characters are rejected and fall back to
    path-style in `s3raw`; `s3raw` propagates response body read errors, guards non-finite throttle rates and accepts
    namespace-prefixed `VersioningConfiguration` XML.
  - Chunked decoding caps trailers at 64, rejects bare CR/LF and `+`-prefixed chunk lengths, clamps zero chunk sizes and
    checks encoded length arithmetic for overflow.
  - Fault rule `most` caps are checked and updated atomically under one lock; caller header extraction strips control
    characters; container network detection stops at `--`; default TLS `ClientConfig` is cached across `asis` requests.
- **Redaction and secrets**:
  - `Record::redacted()` is strictly idempotent on truncated error and request bodies; URL passwords in `transport_error`
    and SigV2 presign query parameters in `copy::curl` are masked; single-quoted literal `$(...)` assignments
    (`'TOKEN=$(...)'`) are scrubbed consistently in Rust and the app.
  - Shared report redaction clears `header.name`, handles unclosed `<Code>` tags, masks `If-Range` ETags, malformed
    `traceparent` values and unknown `x-sonde-*` headers.
  - Probe responses redact headers and error bodies before logging, and register temporary buckets before `CreateBucket`.
- **Core credentials, guard plans and cache paths**:
  - Endpoint IDs reject `.` and `..`; `du` scan cache paths sanitize endpoint and bucket segments and write atomically.
  - Credential HTTP clients disable redirects; `ProcessSource` enforces a 30 s timeout and kills child processes on drop;
    IMDS and container credential sources check HTTP status, sanitize decode errors and enforce the AWS container URI
    allowlist.
  - Guard plans sweep expired in-memory entries, avoid deleting newer plans on stale `--plan` IDs and verify claim tokens
    before unlocking; `EndpointView` redacts embedded URL passwords; `Sonde::client` guards cache insertion against
    concurrent config reloads; `JobManager::wait` reads state and result under one lock; `DemoServer` aborts its task on
    drop and bounds request header/body sizes.
- **Analysis, decoders and formatting**:
  - `waits_ms` ignores zero-duration records so trailing 0 ms requests no longer absorb cumulative wait time.
  - `fixedit` rejects drive/root-relative paths, creates temporary files with `0600` permissions and `O_EXCL` (`create_new`),
    and eliminates concurrent temp-file collisions.
  - `RunWriter::seal` synchronizes with `Queue::send` under the queue mutex; live `read_on` caps per-poll reads at 64 MiB;
    `Calls::add` uses an index hint; `index::update` avoids cloning on every write; replay seed generation and OTLP early
    span buffers are bounded; OTLP timestamp and `size_text` conversions check overflow; `sonde_fmt::to_fixed` handles
    non-finite values without panicking.
  - FlatBuffers offsets use checked arithmetic; SSTable decoding accounts for per-entry overhead and lowers the memory
    budget floor to 16 MiB; `DirSource::get` verifies regular files and performs ranged seeks; quadratic loops in SlateDB
    and Woodpecker decoders are reduced to linear time.
- **Desktop app, Web Viewer and CLI**:
  - Bridge restricts `open_page` to regular `.html` files inside `shared/`, blocks `toml_plan_of` and `code_change` on
    external runs, preserves original recording policy in `run_again`, blocks deleting runs with active trials, quotes
    shell exports, filters blank credential fields and sanitizes `du` export filenames.
  - CLI `run --listen` handles `SIGINT` and `SIGTERM` synchronously without a startup signal race and quotes shell exports;
    `share` uses secure temporary files; `runs prune` updates the index; `endpoints`, `layout`, `replay`, `show --app` and
    `mpu abort --yes` align exit codes and avoid burning saved plans on informational re-scans.
  - Frontend aligns `types.ts` with Rust, cancels in-flight scans on unmount across Browse/Capacity/Layouts/Multipart,
    prevents stale async callbacks in Endpoints/Browse/Runs/run.ts, hashes full paths in `windowId`, fixes `kindRates`
    O(N²) copying and wires `onCaller` and bounds checks in `RunViewer`.
- **GitHub Action, `install.sh` and release supply chain**:
  - `action/sonde-action.sh` checks non-empty `.trials` with `jq` instead of `grep '"standing"'` and only updates PR
    comments authored by `github-actions[bot]`.
  - `install.sh` strictly validates dotted versions (blocking path traversal), enforces HTTPS/TLS 1.2 in `curl` and pins
    `--signer-workflow` in `gh attestation verify`.
  - `fuzz.yml` validates numeric `seconds` via `env:`; `release.yml` checks versions across `Cargo.toml`, `app/nsh.json`
    and `viewer/nsh.json`, runs `sha256sum -c SHA256SUMS` before attesting/publishing and protects temporary signing keys
    with `umask 077` and `trap`; `build.yml` normalizes Windows desktop `.sha256` output; macOS signing/notarization/DMG
    scripts add `umask 077` and `trap` cleanup; `deny.toml` denies crates.io wildcard versions; Dependabot covers
    `sign-windows`, `fuzz` and `gen-slatedb`.

### 中文

- 修复（代理与协议边界）：限制 `x-id` 不能跨 HTTP 方法伪造分类，`Made::object` 仅记录 `PUT`/`POST` 写入；在 `no-delete` 下拒绝多子资源组合请求与重复的 `uploadId`/`versionId` 删除参数；SigV2 拒绝未签名的非 V2 子资源；收紧桶名校验与 `s3raw` 路径回退、传播响应体传输错误、防护非有限限速并支持带命名空间的 `VersioningConfiguration` XML；分片解码限制 trailer 数量并拒绝裸回车换行与 `+` 前缀，校验编码长度溢出；故障计数 `most` 原子加锁防并发超发；清理调用者控制字符并缓存默认 TLS 配置。
- 修复（脱敏与凭证安全）：`Record::redacted()` 在截断响应体上保持严格幂等，脱敏 `transport_error` 中的 URL 密码与 `copy::curl` 的 SigV2 参数，Rust 与应用同步修复单引号内字面量 `$(...)` 的脱敏；分享脱敏清空程序名、修复未闭合 `<Code>` 并收紧 `If-Range`/`traceparent`/未知 `x-sonde-*` 头；探针日志脱敏并在建桶前登记临时桶。
- 修复（核心与并发）：拒绝 `.`/`..` 端点 ID，消毒并原子写入 `du` 扫描缓存；凭证 HTTP 客户端禁用重定向，`ProcessSource` 加 30 秒超时与退出清理，IMDS/容器凭证校验状态码与 URI 允许列表；`Guard` 清理过期计划、校验 claim 令牌并防止旧 `--plan` 删新计划；`Sonde::client` 用代次防止配置重载后缓存旧客户端；`DemoServer` 退出中止任务并限制头/体大小。
- 修复（分析、解码与格式）：`waits_ms` 忽略 0 ms 记录修复等待时间误归因；`fixedit` 拒绝盘符/根路径并以 `0600`+`O_EXCL` 原子替换；线性化 `RunWriter::seal`、限制单次读取 64 MiB、消除多处平方复杂度与 FlatBuffers/SSTable/OTLP 溢出边界；`DirSource::get` 校验常规文件并按范围 `seek` 读取；`to_fixed` 防护 `NaN`/`Inf` 免 panic。
- 修复（应用、Viewer 与 CLI）：桌面桥接限定 `open_page` 仅打开 `shared/` 内的 `.html` 文件，阻止外部运行调用 `toml_plan_of`/`code_change`，`run_again` 继承原策略，禁止删除试验中的运行；CLI `run --listen` 同步注册 `SIGINT`/`SIGTERM` 消除启动竞态并转义导出值，修复 `share` 临时文件、`runs prune` 索引与各命令退出码；前端对齐类型定义、修复多页面卸载/切换异步竞态、消除 `kindRates` 二次拷贝并补全 `RunViewer` 调用者筛选。
- 修复（Action、`install.sh` 与发布供应链）：Action 用 `jq` 判断 `trials` 且仅更新 `github-actions[bot]` 的 PR 评论；`install.sh` 严格校验版本号、强制 HTTPS/TLS 1.2 并固定 `--signer-workflow`；发布流程校验全部版本清单并在签名发布前执行 `sha256sum -c`，所有临时密钥脚本补充 `umask 077` 与 `trap` 清理；`deny.toml` 禁止通配符依赖并扩展 Dependabot 覆盖范围。

## [35.0.0] - 2026-12-05

sonde's figures tell one truth: a run has one time, every count between runs moves only past chance, a finding's
time is replayed along the run's chains of requests, and the plan's savings add up. The demo store answers as S3
does and is reached with `-e demo` everywhere. The app opens on what to do, says it in one headline, and asks in
History whether a fix worked. A major: some stable meanings are redefined.

### Changed

What breaks, and why this is a major:

- **`replay` exits 1 when the program will not run on the store** (was 2), as `run --verdict` and `check` use 1;
  2 is only different, 70 objects left behind. A store that does not verify a checksum, an SSE-C key, retention or
  a presigned URL's expiry is a caveat, not "won't run".
- **`simulated` is the run's chains of requests timed again** (each request after the one it waited for, the
  program's own work kept), `low`–`high` the two readings of which request each follows; absent when the chains
  cannot be told, `savesMs` (attributed) then alone. An 8-worker pool's range went from 37.7 ms–71 s to 68.3–68.4 s,
  against 68.75 s saved.
- **A diagnosis's savings are what it adds after those above it** (`savesMs`, `savesCost`, `savesRequests`,
  `simulated`): fixes that take away the same requests no longer each count them, and the savings add up to the
  plan's total ("after the changes above").
- **A count between runs moves only past chance**, as a count and against the run's other requests (less what the
  other findings no longer send): 3 → 4 is the same, a finding's state, `since.verdict` and `run --verdict` follow.
  **Failures count only requests the program gave up on** (`obs.errors|…`): a 500 the SDK retried into a 200 no
  longer makes a run worse. `[check.findings]` is held as written, as before.
- **`since.change.calibration.verdict` may be `unknown`** (empty text): no calibration is said with no noise band.
- **`check --init` holds a program's run to its baseline** (`baseline = "auto"`, set when it has none) and writes
  no `max-requests` or `max-errors` repeating it (`maxRequests` is the baseline's); a run of no program keeps them.
- **`runArgs` and `verify` say `-e demo`**, not `--demo`.
- **`check --set-baseline` sets the baseline and stops** (exit 0, nothing on stdout): it no longer checks the run
  too, so a budget given with it is not checked. Check the run with `sonde check` after it.
- **`headroom[].reference` is the median rate the prefix was throttled at**, per kind, from 3 throttles (was the
  fewest started in the second before a throttle); with fewer, S3's published rates. `headroom[].of` is the kind
  most throttled (was the one nearer its limit).

And:

- History's "Write sonde.toml…" and `check --init` write one file for a run (the run the program's baseline where
  it has none), and both refuse a tour's run, the app's or `sonde run --demo`'s.
- A run's time is the program's, start to exit, everywhere: a finding's saving (≈X of Y), the replay, since and
  `runs` agree, and `run` and `show` of one file say the same figure; an imported run says its request span once.
- A fixed finding's time is said as attributed, not predicted.
- A busy prefix's throttled rate is the median over its throttles, each against its own kind of request, from 3
  throttles on; a throttling finding says that rate and advises backing off with jitter, not a number in flight.
  s5cmd's `--numworkers` is half its most in flight.
- On the demo store, whose times are indicative (said once, on the time line), requests one after another are no
  warning and the plan is ranked by money, then requests.
- Small files written one PUT each are found whatever their folders (`out/part-{n}/rec.json`); two config files are
  not.
- `check`'s findings and warnings are one row in text.
- `sonde show`, `check` and the app read runs that re-read a footer or re-list prefixes between writes in linear
  time (400 thousand requests: 2–4 s, was 30–37 s); comparing a run of many prefixes each listed twice holds less
  than half the memory (409 MiB, was 962). `sonde import` streams an OpenTelemetry trace of one document (300
  thousand spans: 128 MiB, was 4.4 GiB), and its `--help` names the format.
- Applying a setting's fix writes the file whole, then replaces it, keeping its permissions; in a folder too large
  to look through whole, the fix's advice alone.
- The app: a run that ends with findings opens on Operations. One headline says the verdict and what changed since
  the run before; pressing it opens History. History asks "Did it work?": CI, what changed (against the run before,
  the baseline or any run), trials, and trends from three runs. Group by is the Time pane's by-kind table's title
  (kind, prefix, code line, size, key). The sidebar says what changed since the program's run before; the palette's
  recent runs show the time first. Nothing is shown where there is nothing: no failures card, empty columns or
  second zoom. Record…'s Start recording is its primary.
- Internal: a release waits for CI's `decisive` job, taking a run still going, two hours at most from its start;
  the macOS and Windows tours and UI tests run nightly and by hand, Linux's on every change, its pictures checked as
  its tour ends; every tour and UI job has a time limit; nsh is cached once built; the probes' verdicts on Ceph,
  RustFS and the demo store are held to snapshots, Ceph's image by digest; the app's tests run under cmd.exe on
  Windows; memory budgets a tenth over what was measured, new ones for what was quadratic; sonde-core drops `sha2`.

### Added

- `show -f json`: each diagnosis's `members[]` (every finding with its own `at` and `fix`; the text names each
  one's line and change, and the app shows them) and `level`, as `check` holds warnings (`findings[].level` with
  `--all`); `predicted.modelled` tells a modelled saving of none from one not known.
- A run says when its SDK, or the checksums it sends, changed since the run before, with the setting for a store
  that is not AWS (`change.sdkChanged`; in the pull request's comment too).
- History's "Write sonde.toml…": the file `check --init` writes, or its change to yours, shown as a diff and
  written on a yes; refused if the file changed since.
- The demo store answers the probes as S3 does: checksums, conditional writes, copies, multipart rules, versions,
  Object Lock, SSE-C and limits ([probes.md](docs/probes.md#the-demo-store)). `-e demo` reaches it from every
  command that takes an endpoint; `run --demo --listen` works.

### Removed

- The Compare page, its ⋯ item and its link (`compare.open`, `compare.none`, `compare.noRuns`, `fix.compare`), and
  comparing runs of two programs (`compare.otherPrograms`): History compares.
- Group by over Operations, and by SDK or status (`split.by.none`, `split.by.sdk`, `split.by.status`,
  `byGroup.sdk`, `byGroup.status`).
- "Copy sonde check --init" (`history.copyInit`: Write sonde.toml…); the prefix bars' share beside each
  (`prefixUse.peakBrief`: said once under the chart); the sentence repeating "What are the bytes?"'s legend
  (`du.partsText`); the prefix tree in Buckets' sidebar; two-point trends.

### Fixed

- A range whose ends read the same is one figure ("513 ms"), headroom's too; "1 requests" is singular.
- Polling replaced by a backoff reads fixed, not "less" forever.
- One retry in a quiet second no longer says a prefix was throttled at "about 1 requests a second: ×0.0"; the words
  and the JSON round alike.
- Packing small files is credited as a fix, not "the workload shrank".
- "The command changed" is said once, not on every finding; the program's own work once.
- A request still in flight when a recording ends is counted and said, no longer silently lost; a live run whose
  last line is past 1 MiB is no longer read from its middle.
- Next lines after a `--url` session say `--url URL`, not `-e adhoc`; `runs prune` names the trial files it deletes,
  in its dry run too; plans say "Abort 2 multipart uploads", not "2 item(s)".
- The app's words fit: prefix bars, the trial strip's medians, waterfall keys, Output's time column, the bodies
  sentence, small multiples' scale, History's cost trend (zh), and the palette's placeholder matches Search.
- A run another program writes again (`-o`) whose reading in place failed or was lost is read again, no longer left
  shown as it was, said nowhere.

### 中文

- 变更（不兼容）：程序无法在该存储上运行时，`replay` 以 1 退出（原为 2），与 `run --verdict`、`check` 一致；2 只表示行为不同，
  70 表示留下了对象。存储不校验校验和、SSE-C 密钥、保留期或预签名 URL 过期只算注意事项，而非“无法运行”。
- 变更（不兼容）：`simulated` 按运行的请求链重新计时（每个请求跟在它等待的请求之后，程序自身的工作保留），`low`–`high` 为
  “每个请求跟随哪个”的两种读法；请求链无法判断时省略，只给出归因的 `savesMs`。8 个 worker 的线程池范围从 37.7 ms–71 s 变为
  68.3–68.4 s（实际节省 68.75 s）。
- 变更（不兼容）：诊断的节省（`savesMs`、`savesCost`、`savesRequests`、`simulated`）是其在上方各项之后的增量：去掉同一批请求的
  修复不再各算一次，各项之和等于计划总计（“在以上改动之后”）。
- 变更（不兼容）：运行之间的计数只有超出偶然（按计数，也相对于运行的其他请求，扣除其他发现不再发送的请求）才算变化：3 → 4 为相同，
  发现的状态、`since.verdict` 和 `run --verdict` 随之而定。失败只计程序放弃的请求（`obs.errors|…`）：SDK 重试成功的 500 不再让
  运行变差。`[check.findings]` 仍按所写数字执行。
- 变更（不兼容）：`since.change.calibration.verdict` 可为 `unknown`（文字为空）：没有波动范围时不给出校准。
- 变更（不兼容）：`check --init` 以基线约束程序的运行（`baseline = "auto"`，没有基线时设定），不再写入与之重复的 `max-requests`
  或 `max-errors`（`maxRequests` 即基线的上限）；没有程序的运行仍会写入。
- 变更（不兼容）：`runArgs` 与 `verify` 写作 `-e demo`，而非 `--demo`。
- 变更（不兼容）：`check --set-baseline` 只设定基线后即结束（退出 0，stdout 无输出），不再同时检查运行，与之同给的预算不会被检查；
  之后请用 `sonde check` 检查运行。
- 变更（不兼容）：`headroom[].reference` 为该前缀被限流时速率的中位数（按请求种类，至少 3 次限流；原为限流前一秒内开始的最少请求数），
  不足 3 次时用 S3 公布的速率；`headroom[].of` 为被限流最多的种类（原为更接近上限的种类）。
- 变更：应用的“写入 sonde.toml…”与 `check --init` 对同一运行写出同一文件，两者都拒绝导览的运行。
- 变更：一次运行的时间处处是程序从启动到退出的时间：发现的节省（约 X，占 Y）、重放、与上次相比和 `runs` 一致，同一文件的 `run`
  与 `show` 给出同一数字；导入的运行只说一次其请求跨度。
- 变更：已修复发现的时间标为“归因”，而非“预计”。
- 变更：繁忙前缀的限流速率取各次限流的中位数，每次只与同类请求比较，至少 3 次才给出；限流发现给出该速率并建议带抖动地退避，而非
  同时进行的请求数。s5cmd 的 `--numworkers` 取其最多同时进行数的一半。
- 变更：在演示存储上（其耗时仅供参考，只在时间行说一次），串行请求不是警告，计划按费用、再按请求数排序。
- 变更：逐个 PUT 写入的小文件无论在哪个文件夹都能发现（`out/part-{n}/rec.json`）；两个配置文件不算。
- 变更：`check` 的发现与警告在文本中合为一行。
- 变更：`sonde show`、`check` 和应用读取在写入之间反复读取 footer 或反复列举前缀的运行，耗时与请求数成线性（40 万个请求 2–4 秒，
  以前 30–37 秒）；比较许多前缀各被列举两次的运行，内存不到以前的一半（409 MiB，以前 962）。`sonde import` 以流式读取单个文档的
  OpenTelemetry trace（30 万个 span 占 128 MiB，以前 4.4 GiB），`--help` 写明了该格式。
- 变更：应用设置修复时先完整写出文件再替换原文件，保留其权限；文件夹太大、无法全部查看时只给出修复建议。
- 变更：应用：以发现结束的运行停在“操作”。一行标题给出结论与相对上次的变化，点击进入“历史”。“历史”回答“有效吗？”：CI、变化（对比
  上次、基线或任一运行）、试验，三次运行起显示趋势。分组移至“时间”页按类型表格的标题（类型、前缀、代码行、大小、键）。侧栏显示
  相对同程序上次运行的变化；命令面板的最近运行先显示时间。没有内容就不显示：没有失败卡片、空列或第二个缩放。“录制…”的“开始录制”
  为主按钮。
- 变更（内部）：发布等待 CI 的 `decisive` 任务，可接受仍在进行的运行，从其开始最多等两小时；macOS 与 Windows 的巡览和界面测试改为
  每晚及手动运行，Linux 的每次变更都运行，其截图在巡览结束后即检查；每个巡览与界面测试任务都有时间上限；nsh 构建完即缓存；探测在
  Ceph、RustFS 与演示存储上的判定都与快照对照，Ceph 镜像按摘要固定；应用测试可在 Windows 的 cmd.exe 下运行；内存预算比实测高出
  一成，并为曾经是平方复杂度的情形新增预算；sonde-core 不再依赖 `sha2`。
- 新增：`show -f json` 中每项诊断的 `members[]`（每个发现及其自己的 `at` 与 `fix`；文本写出每个的代码行与改动，应用也会显示）
  和 `level`，与 `check` 对警告的判定一致（`--all` 时有 `findings[].level`）；`predicted.modelled` 区分模型算出的零节省与未知。
- 新增：当 SDK 或其发送的校验和与上次运行不同时，运行会指出，并对非 AWS 存储给出相应设置（`change.sdkChanged`；拉取请求评论中
  也会显示）。
- 新增：“历史”中的“写入 sonde.toml…”：`check --init` 写出的文件或对现有文件的改动，以差异显示，确认后写入；文件在此之后有变则拒绝。
- 新增：演示存储对探测的回应与 S3 一致：校验和、条件写、复制、分片规则、版本、对象锁、SSE-C 与各项限制（见 docs/probes.md
  “演示存储”）。所有接受端点的命令都可用 `-e demo` 访问它；`run --demo --listen` 可以使用。
- 移除：“比较”页面、其 ⋯ 菜单项与链接，以及跨程序比较运行：由“历史”比较。
- 移除：“操作”上的分组，以及按 SDK、状态分组。
- 移除：“复制 sonde check --init”（改为“写入 sonde.toml…”）；前缀条旁的占比（在图下说一次）；重复“字节是什么？”图例的句子；存储桶
  侧栏中的前缀树；两点趋势。
- 修复：两端相同的范围只写一个数（“513 ms”），余量也是；“1 requests”改为单数。
- 修复：改为退避的轮询判为已修复，而不再一直是“减少”。
- 修复：安静的一秒里一次重试不再让前缀被说成“每秒约 1 个请求：×0.0”；文字与 JSON 取整一致。
- 修复：合并小文件被记为修复，而不是“工作量减少”。
- 修复：“命令已更改”只说一次，不再出现在每个发现上；程序自身的工作也只说一次。
- 修复：录制结束时仍在进行的请求会被计数并说明，不再悄无声息地丢失；正在录制的运行最后一行超过 1 MiB 时不再从其中间开始读。
- 修复：使用 `--url` 后，后续提示写出 `--url URL`，而非 `-e adhoc`；`runs prune` 在试运行中也列出要删除的试验文件；计划写作“中止
  2 个分片上传”，不再是“2 item(s)”。
- 修复：应用的文字放得下：前缀条、试验条的中位数、瀑布图的键、“输出”的时间列、请求体句子、小倍数图的刻度、“历史”的费用趋势（中文），
  命令面板的占位文字与“搜索”一致。
- 修复：另一个程序再次写入（`-o`）的运行，若原地重读失败或丢失，会再读一次，不再停在旧的内容上且毫无提示。

## [34.9.0] - 2026-12-04

sonde says first what limits a run, how sure each figure is, and what a fix would leave; the app changes a setting's
line for you and proves it with the next run; OpenTelemetry traces are a source, and replay says whether a program
fits a store. Nothing stable is removed or redefined.

### Added

- **What limits a run**: `show`, `run` and the app's run header open with one verdict (round trips one after another,
  waiting on the store, concurrency, transfer, throttling, failures, the program) and its share of the time, or say
  they cannot tell. `show -f json` gains `limit`.
- **Replayed time**: each finding's time is beside a modelled range of the run without its requests (`simulated`,
  `predicted.low`/`high`); the next comparable run weighs that prediction against the time measured
  (`since.change.calibration`).
- **What a figure rests on**: JSON estimates carry `basis` (measured, derived, modelled).
- **The slowest requests and busy prefixes**: where the slowest 1% spent their time (first byte, transfer, failures,
  new connections; `tail`), and how far a busy prefix is from S3's per-prefix rates (`headroom`, modelled).
- **A ledger by caller**: each line of the program's requests, bytes, time, cost and findings (`ledger`;
  `show --all`; a card in the Time pane).
- **Change a setting from the app**: a finding whose fix is an engine setting set on a line of a settings file in
  the program's folder offers "Change FILE:LINE…": the edit shown as a diff, written only on a yes and only as shown,
  undoable while the line stands (nothing of the file is copied), then Run again, whose since says whether it worked.
  Only the one line that sets the key; code is never edited.
- `sonde run --verdict` exits 0 better, 3 same, 1 worse, 5 cannot tell against the program's run before;
  `show -f json` gains `since.verdict`.
- `sonde import` reads OpenTelemetry traces (OTLP JSON, one document or one per line, gzipped or not): an SDK's S3
  calls, each with the line of the program that made it.
- Replay ends with whether the program fits the store (fits, caveats, won't run as it is) and why, with the setting
  that changes it (newer AWS SDKs' checksums: `AWS_REQUEST_CHECKSUM_CALCULATION=when_required`); `fit` in replay JSON
  and in the app's Compare.

### Changed

- A finding's time reads "attributed", not "saves"; a busy prefix is a hint of a hot partition, not proof.
- The PR comment links the report under its heading, folds each new finding's fix with the `sonde run --verdict`
  command that checks it, and offers a tighter budget when a run beats its baseline.
- Recording keeps up under many requests at once: the run's file is written on a thread of its own, in batches at
  most 50 ms apart (a crash loses at most that). Findings are made by one detector per kind, in the order they always
  were: nothing they say changes.
- Internal: a release waits only for its decisive CI jobs; UI tests also run on macOS and Windows, as information;
  the tour and the app's tests wait for what they check, against a fixed now (`SONDE_NOW`); the CLI and the app hide
  a command's secrets against one shared set of cases.

### Fixed

- `check --init` after the tour writes the folder's program, not the tour's; naming the tour's run is refused.
- Commands hide a secret after `--password= `, after a header named alone, and in a shell script quoted in pieces or
  not at all.
- On Windows, sonde started twice at once no longer fails making its local TLS certificate ("Access is denied" on its
  lock while the other let go of it).

### 中文

- 新增：运行受什么限制：`show`、`run` 和应用的运行标题首先给出一个判定（逐个往返、等待存储、并发、传输、限流、失败、程序本身）
  及其所占时间比例，无法判断时如实说明。`show -f json` 新增 `limit`。
- 新增：重放时间：每个发现的时间旁附去掉其请求后重放本次运行的模型估算范围（`simulated`、`predicted.low`/`high`）；下一次
  可比的运行会把该预测与实测时间对照（`since.change.calibration`）。
- 新增：JSON 中的估算注明依据（`basis`：实测、推导、模型）。
- 新增：最慢请求的时间去向（首字节、传输、失败、新连接；`tail`），以及繁忙前缀距 S3 每前缀速率还有多远（`headroom`，模型估算）。
- 新增：按调用方的账目：程序每一行代码的请求、字节、时间、费用和发现（`ledger`；`show --all`；时间面板中的卡片）。
- 新增：在应用中修改设置：若发现的修复是程序文件夹中某个设置文件某一行的引擎设置，应用会提供“修改 文件:行…”：先以差异显示改动，
  确认后才按所示写入，只要该行未变即可撤销（不复制文件内容），然后可再次运行，由下一次运行说明是否奏效。只修改设置该键的那一行；
  从不修改代码。
- 新增：`sonde run --verdict` 按与程序上一次运行相比的结果退出：0 更好、3 相同、1 更差、5 无法判断；`show -f json` 新增 `since.verdict`。
- 新增：`sonde import` 可读取 OpenTelemetry 追踪（OTLP JSON，单个文档或每行一个，可压缩）：SDK 的 S3 调用，以及发起每个调用的代码行。
- 新增：重放最后给出程序是否适合该存储（适合、有保留、按现状无法运行）及原因，并给出改变结果的设置（较新 AWS SDK 的校验和：
  `AWS_REQUEST_CHECKSUM_CALCULATION=when_required`）；重放 JSON 新增 `fit`，应用的比较页也会显示。
- 变更：发现的时间改称“归因”而非“节省”；繁忙前缀只是热分区的迹象，而非证明。
- 变更：PR 评论在标题下链接报告，把每个新发现的修复及验证它的 `sonde run --verdict` 命令折叠在一起，并在运行优于基线时建议收紧预算。
- 变更：并发请求多时录制也跟得上：运行文件由独立线程按批写入，每批间隔不超过 50 毫秒（崩溃最多丢失这段）。各项发现现由按类划分的
  检测器给出，顺序与以往相同，结论不变。
- 变更（内部）：发布只等待决定性的 CI 任务；界面测试也在 macOS 和 Windows 上运行，仅供参考；界面巡览和应用测试等待所检查的条件，
  并以固定的“现在”（`SONDE_NOW`）为准；命令行与应用按同一组共享用例隐藏命令中的机密。
- 修复：运行导览后，`check --init` 写入的是当前文件夹的程序而非导览的；指定导览的运行会被拒绝。
- 修复：命令中隐藏以下位置的机密：`--password= ` 之后、单独给出名称的请求头之后，以及分段引用或未加引号的 shell 脚本中。
- 修复：在 Windows 上同时启动两个 sonde 时，生成本地 TLS 证书不再失败（另一个进程释放锁的瞬间出现“拒绝访问”）。

## [34.8.0] - 2026-12-02

No secret in a committed CI step, figures right through `share --redact`, ranges read one by one found, and the app
follows a run as it is stopped or written again. Nothing stable is removed or redefined.

### Added

- **Small ranges near one another** (`obs.nearranges`): ranged reads of one object under 1 MiB each, within 1 MiB of
  one another, each with its own request; read them in one (object_store's `get_ranges`). Columns pruned far apart
  are never a group. `show -f json`'s `kind` gains `obs.nearranges`.
- **A run written with `-o`** (or any file opened from elsewhere) is followed: written again, it is read again in
  place, or a notice offers Reload while you are filtering or inspecting.
- **Caller as a filter**: a line of the program (or an imported log's requester) narrows the operations, from Group
  by, a finding's lines of code or a request's inspector; Esc or ✕ clears it like the other filters.

### Changed

- `sonde check --init` and the app's Copy CI step write no secret of the command: a variable it sets is read from
  the repository's secrets (`env:`) unless it is a plain setting, any other secret is written `…` to replace with
  `$NAME`; the command is one quoted YAML string, so `a: b`, ` #` or a line break no longer breaks the workflow.
  `check --init -f json` gains `secrets` and `hidden`.
- Stop opens the run on its operations and findings, said to be partial; while a run grows the Time pane's charts
  keep their places.
- `obs.rangeagain` counts the same bytes however they were asked (`bytes=-8`, then its offsets); `obs.hot` counts
  HEADs asked again of an object read by range (DuckDB: `enable_http_metadata_cache`).
- The proxy asks the store for uncompressed answers (an object's bytes as the program asked them), so compressed
  listings and errors are read.

### Fixed

- Commands hide more secrets, in the app and in sonde alike: after a line break or tab, in a quoted URL with a space,
  in a password holding `,` or a space, in curl's `-H'…'`, `-uuser:pw` and quoted options, after a shell named in
  quotes, and before a `$(…)`.
- A 200 whose body is an S3 `<Error>` is its own failed row (99 healthy 200s no longer read as 100 failures), takes
  a failure's colour, and is not billed when it stands for a 5xx.
- `sonde share --redact` keeps connections, listed keys, retries, sonde's own answers, keys not deleted and copies,
  with names as tokens.
- Paging or opening an operation of a run whose file was replaced no longer shows the new file's operations under
  the old view.
- Stragglers are measured from each part's last stored attempt; range coverage leaves out failed and short reads as
  bytes read again does; Layouts finds SlateDB's `gc` folder and a listing's prefix, and says when it finds no root;
  an unsigned aws-chunked upload without its decoded length is checked and recorded by its payload, and a
  DeleteObjects near 4 MiB is no longer refused under `no-delete`.

### 中文

- 新增：彼此相近的小范围读取（`obs.nearranges`）：同一对象上每段不足 1 MiB、间隔不超过 1 MiB 的范围读取各用一个请求，
  应合成一个（object_store 的 `get_ranges`）；相隔很远的列裁剪读取不会被算作一组。`show -f json` 的 `kind` 新增取值
  `obs.nearranges`。
- 新增：跟随用 `-o` 写出的运行（或从别处打开的文件）：文件重写后原地重新读取；正在筛选或查看请求时，改为提示“重新读取”。
- 新增：按调用位置筛选：程序的代码行（或导入日志的请求者）可从分组、发现中的代码行或请求检查器筛选操作，Esc 或 ✕
  清除，与其他筛选一致。
- 变更：`sonde check --init` 与应用的“复制 CI 步骤”不再写出命令中的机密：命令设置的变量除普通设置外改从仓库机密读取
  （`env:`），其余机密写作 `…`，待替换为 `$NAME`；命令写成一个带引号的 YAML 字符串，`a: b`、` #` 或换行不再破坏工作流。
  `check --init -f json` 新增 `secrets` 与 `hidden`。
- 变更：停止后，运行直接显示其操作与发现，并注明为部分运行；运行进行中，时间面板的图表保持原位。
- 变更：`obs.rangeagain` 按实际字节判断同一范围（先 `bytes=-8`、再按偏移读取也算再次读取）；`obs.hot` 现在也统计按范围
  读取的对象被反复 HEAD 的情况（DuckDB：`enable_http_metadata_cache`）。
- 变更：代理向存储请求不压缩的应答（对象本身的字节仍按程序的要求），压缩的列举结果与错误也能被读取。
- 修复：应用与 sonde 隐去命令中更多机密：换行或制表符之后、带空格的引号 URL 中、含 `,` 或空格的密码、curl 的 `-H'…'`、
  `-uuser:pw` 与带引号的选项、带引号的 shell 名之后，以及 `$(…)` 之前。
- 修复：正文为 S3 `<Error>` 的 200 单独成为失败的一行（99 个正常的 200 不再显示为 100 个失败），使用失败的颜色；代表 5xx
  时不计费。
- 修复：`sonde share --redact` 保留连接、列举的键、重试、sonde 自己的应答、未删除的键与复制，其中的名称替换为令牌。
- 修复：运行文件被替换后，翻页或打开操作不再在旧视图下显示新文件的操作。
- 修复：慢分片按每个分片最后一次存储成功的尝试计算；范围覆盖与“重复读取的字节”一样不计失败和截断的读取；“布局”能识别
  SlateDB 的 `gc` 目录和列举的前缀，找不到根目录时会提示；未声明解码长度的无签名 aws-chunked 上传按其负载校验和记录；
  接近 4 MiB 的 DeleteObjects 在 `no-delete` 下不再被拒绝。

## [34.7.0] - 2026-12-01

The figures right and alike in the CLI and the app, the CI loop closed, and the run's time the program's. Each chart
appears when it can say something. Nothing stable is removed or redefined.

### Added

- **The program's own time**: a run says how long the program ran and how long before its first request
  (`summary.programMs`, `beforeFirstMs`); `runs`, trials and `show` say the same figure.
- **New figures where they belong**: time in failed attempts, bytes read more than once, LIST keys per request, the
  mean in flight beside the peak, the connections a run opened (header, lanes, the request inspector), the wait
  between an SDK call's attempts (`#12 503 → 120 ms → #19 200`), and what deletes left as noncurrent versions.
  JSON: `signals.errors.failedMs`, `transportCauses`, `signals.bytes.readAgain`, `signals.listing`,
  `signals.inFlight.mean`.
- **CI from the app**: History says which sonde.toml holds the program and to what, or offers
  `sonde check --init`; Copy CI step gives the Action's step (`--path-style`, `--ca-file` as the run was reached).

### Changed

- `check --init` writes `baseline = "auto"`: `--set-baseline` then `check` compares. A failed check ends with
  `next:`; `check -f json` has `verify`.
- Said once: a trial's result (under "Under faults", with its fix), a run that sent nothing (its own client's way),
  `verify` without flags the command takes anyway; `runs` names the program.
- The Time pane shows a chart when the run can fill it: totals, not rates or percentiles, under 20 requests; kinds
  over time with two kinds (now on one log scale); cost over time from a cent; lanes as a sentence when nothing
  overlapped. One wording, "waiting on the store".

### Fixed

- A CompleteMultipartUpload answered 200 `<Error>` that the SDK retried into success is not given up (34.6.0
  counted it, failing `max-errors`); `show`, `check` and the app pair retries by the SDK's numbers alike.
- "A connection opened for each request" past four in five only, not for a pool growing, held as present (34.6.0's
  count made `[check.findings]` fail as the workload grew); a command is told to run one process.
- A store sonde could not reach is said once with its cause; `replay` with no endpoint uses the AWS default chain;
  `show` says a sonde.toml that does not read.
- Commands hide presigned signatures, a secret header (or one named as one, `X-Api-Key`) and `-u user:password`; a
  store not reached is said without its error's URL; a store's own `x-sonde-*` headers are dropped.
- `show --by` bytes read match the summary; body sizes count bodies with content; one row per status code; an
  operation's time to the microsecond; a trial's median on a log scale; costs with their currency everywhere.

### 中文

- 新增：程序自身耗时：运行会说明程序运行了多久、首个请求前花了多久（`summary.programMs`、`beforeFirstMs`）；`runs`、试验与 `show` 使用同一个数字。
- 新增：在合适的位置展示新指标：失败尝试耗时、重复读取的字节、每次 LIST 返回的键数、平均与峰值在途、运行打开的连接数（页头、并行通道、请求检查器）、SDK 各次尝试之间的等待（`#12 503 → 120 ms → #19 200`），以及删除后留下的非当前版本。JSON：`signals.errors.failedMs`、`transportCauses`、`signals.bytes.readAgain`、`signals.listing`、`signals.inFlight.mean`。
- 新增：在应用里接上 CI：历史页说明哪个 sonde.toml 约束此程序、约束什么，没有时可复制 `sonde check --init`；“复制 CI 步骤”给出 Action 步骤（按运行时的方式带上 `--path-style`、`--ca-file`）。
- 变更：`check --init` 写入 `baseline = "auto"`，`--set-baseline` 之后的 `check` 会对比基线；`check` 失败时以 `next:` 结尾；`check -f json` 带 `verify`。
- 变更：只说一次：试验结果（在“故障下”一节并附修复）、零请求运行（只给所用客户端的做法）、`verify` 不再带命令本就会用的参数；`runs` 显示程序名。
- 变更：时间面板在运行能填满时才显示对应图表：少于 20 个请求给总数而非速率或百分位；至少两种请求类型才显示类型随时间变化（现共用一条对数刻度）；费用满一分才显示费用随时间变化；请求从未重叠时并行通道只用一句话说明。统一用语“等待存储”。
- 修复：SDK 重试成功、返回 200 `<Error>` 的 CompleteMultipartUpload 不再算作放弃（34.6.0 会因此让 `max-errors` 失败）；`show`、`check` 与应用按 SDK 编号配对重试，结果一致。
- 修复：“每个请求新开连接”只在超过五分之四时提示，连接池扩容不计，按有无判断（34.6.0 按请求数计，工作量一增长 `[check.findings]` 就失败）；命令行客户端给出“用一个进程处理整批”的改法。
- 修复：连不上存储时说一次原因；未配置端点时 `replay` 走 AWS 默认凭据链；sonde.toml 读不了时 `show` 会说明。
- 修复：命令中隐藏预签名签名、敏感请求头（含名字表明是密钥的，如 `X-Api-Key`）和 `-u user:password`；无法连接存储时不再带出错误中的 URL；丢弃存储自带的 `x-sonde-*` 响应头。
- 修复：`show --by` 的读取字节与摘要一致；正文大小只统计有内容的正文；每个状态码一行；操作耗时精确到微秒；试验中位数用对数刻度；各处费用带币种。

## [34.6.0] - 2026-12-01

What a run went through, said where it was hidden: a connection opened for each request, a 200 that failed, a
batch's keys not deleted; the Time pane's charts narrow what they show; secrets hidden the same way everywhere.
Nothing stable is removed or redefined.

### Added

- **Connections**: `show -f json`'s `signals.connections` counts the connections a program opened, and the finding
  `obs.connections` says when most requests each opened their own: make one client and keep it.
- **Press a chart to narrow the operations**: a status, a latency bar or a prefix on the Time pane, as a kind; one
  chip, a second press or Escape shows all again. A shared page narrows by kind too.
- **The request inspector** shows an SDK call's attempts (`#12 503 → #19 200`) and, for an object read by ranges,
  which bytes were read once or again; a multipart upload's waterfall marks a part twice its siblings' median.
- **From a run to its table**: a SlateDB or Iceberg operation opens Buckets › Layouts at its root; unfinished uploads
  open at their folder.

### Changed

- A run with no requests says the same lines in the app as `sonde run` does (the program's own client first),
  whenever it is opened; the app's six-client text (`run.none*`) is gone for them.

### Fixed

- **A CompleteMultipartUpload or copy answered 200 with an `<Error>`** is the failure it is (under no-delete it made
  nothing), and **the keys a DeleteObjects did not delete** stay in what a run leaves.
- **Secrets**: the app hid fewer than the CLI (the word after `--password`, a URL's password) and masked an object's
  `--key`; both now hide a secret quoted in pieces or in escaped quotes and each password in a list of URLs, read
  `-c` as a script only after a shell, and read a hundred nested quotes at once. Redacting a presigned URL or text
  twice changes nothing again.
- **The proxy** read a control document sent chunked up to 1 GiB (now 4 MiB) and recorded an unsigned aws-chunked
  body's framing as its size.
- **Iceberg**: a format v1 table's inline manifests are read (every live file was called an orphan); what expiring
  frees is not said while a manifest did not read.
- The app's History holds a run to its project's budget with no baseline; `max-waiting` and prices refuse NaN, `inf`
  and below 0; runs of one name written with `-o` in two folders keep a noise band; the `du` CSV keeps a prefix a
  cell; the weekly fuzzing ran no target since 34.4 and runs all 15.
- syn 3 and TypeScript 7 for the fix checks; Maven's dependency plugin 3.11.0.

### 中文

- 新增：`show -f json` 的 `signals.connections` 统计程序打开的连接数；当大多数请求各自新开连接时，新发现 `obs.connections` 会提示：只创建一次客户端并复用。
- 新增：在时间面板按下状态、延迟柱或前缀，只看相关的操作，与按种类筛选相同；同一个筛选标签，再按一次或按 Esc 恢复全部。分享页面现在也会按种类筛选。
- 新增：请求检查器显示一次 SDK 调用的各次尝试（`#12 503 → #19 200`），以及按范围读取的对象哪些字节读了一次、哪些被重复读取；分片上传的瀑布图标出耗时达到同批中位数两倍的分片。
- 新增：从运行跳到表：SlateDB 或 Iceberg 操作可在"存储桶 › 布局"中按表根目录打开；未完成的上传定位到所在目录。
- 变更：零请求的运行在应用里任何时候打开，都显示与 `sonde run` 相同的说明（程序自己的客户端排在最前）；应用原来列六种客户端的那段文字（`run.none*`）不再使用。
- 修复：返回 200 但正文为 `<Error>` 的 CompleteMultipartUpload 或复制请求现在记为失败（no-delete 模式下不算本次写入的对象）；DeleteObjects 未能删除的键会保留在运行留下的对象中。
- 修复：密钥脱敏：应用此前比 CLI 漏得多（`--password` 后面的值、URL 中的密码），还会误遮对象的 `--key`；现在两端都能隐藏分段引号或转义引号里的密钥以及 URL 列表中每个密码，只有 shell 的 `-c` 才被当作脚本，上百层嵌套引号也能即时处理。对预签名 URL 或文本重复脱敏不再改变结果。
- 修复：代理对分块发送的控制文档最多读入 1 GiB（现为 4 MiB），并把未签名 aws-chunked 请求体的分帧长度记成了大小。
- 修复：Iceberg：v1 表的内联清单现在会被读取（此前所有在用文件都被判为孤儿）；有清单读取失败时，不再给出过期快照能释放的空间。
- 修复：应用历史在没有基线时也按项目预算检查；`max-waiting` 和价格拒绝 NaN、`inf` 和负数；用 `-o` 写到两个目录的同名运行能得到噪声范围；`du` 导出的 CSV 中前缀始终是一个单元格；每周的模糊测试自 34.4 起一个目标都没跑成，现在 15 个全部运行。
- syn 3 和 TypeScript 7 用于修复代码检查；Maven dependency 插件升至 3.11.0。

## [34.5.1] - 2026-11-30

What 34.5.0 said now holds everywhere, its next steps work as written, and a release survives a flaky job. No
field, flag or word is added.

### Fixed

- **A diagnosis kept on purpose comes last with a trial's findings too**; the app's History holds a run as `check`
  does (the project's budget, known findings, `expect`, tolerance and the demo rule); a real run's finding by its
  times alone is held against a demo baseline, and a demo run's is neither written by `check --init` nor said to be
  tightened.
- **The figures agree**: the percentiles and the latency histogram read times as `byKind` does; a 5xx's bytes and
  count are not billed, as its request is not; a store of one's own stores every class for nothing; a trial's
  injected 503 is not counted as throttling in `byKind` or `check`; `show --by -f json` is rounded.
- **Next steps that work as written**: `show`'s text names `verify` with its `--fault`; a trial's own run is
  recorded again as its clean run under that fault; `-o` refused names a free name beside the file;
  `endpoints test` tells credentials this machine lacks from a store that does not answer, with the endpoint's own
  URL; `endpoints list` with none says what `run` records through; a fix with no sonde.toml names `check --init`;
  the head line says how many errors were given up when all were; `run --trial` ends with a `next:` line; the
  tour's run names no step of the reader's.
- **The TLS handshake's 10 s** is for other machines (`--allow-remote`), as documented; this machine's programs wait
  as they did before 34.5.0.
- **CI**: a release waits up to 45 minutes for a failed job's re-run instead of failing; a pull request that changes
  the app runs its tour on macOS and Windows too; Maven names plugins by their coordinates; cargo-deny is pinned;
  the demo's timing test measures the requests the fix removed. sha2 0.11.3 (0.11.2 was yanked), taffy 0.16.1.

### 中文

- 修复：运行带有试验结果时，标为预期的诊断同样排在最后；应用历史与 `check` 用同一套方式检查运行（项目的预算、已知发现、`expect`、容差以及 demo 规则）；基线是 demo 运行时，真实运行中只靠耗时判断的发现照样卡 CI；demo 运行中的这类发现不再被 `check --init` 写入，也不再被提示收紧。
- 修复：各处数字一致：百分位和时延直方图与 `byKind` 采用同一套时长；5xx 的字节和次数与其请求一样不计费；自建存储的任何存储类别都为 0；试验注入的 503 不再在 `byKind` 和 `check` 中算作限流；`show --by -f json` 的数字已取整。
- 修复：下一步照做即可：`show` 文本给出带 `--fault` 的 `verify`；试验运行文件给出的是原始运行加上该故障的命令；`-o` 文件已存在时同时给出旁边可用的文件名；`endpoints test` 区分本机缺少凭据和存储没有应答，并使用端点自己的 URL；`endpoints list` 为空时说明 `run` 默认用什么录制；修好后还没有 sonde.toml 时提示 `check --init`；错误全部最终放弃时首行同样注明；`run --trial` 以 `next:` 行结尾；导览运行不再提示重新录制。
- 修复：TLS 握手的 10 秒限制只针对其他机器（`--allow-remote`），与文档一致；本机程序与 34.5.0 之前一样不受限。
- 修复：CI：发布时 CI 失败会等待最多 45 分钟让重跑通过，而不是直接放弃；改动应用的 PR 也在 macOS 和 Windows 上跑截图；Maven 按完整坐标调用插件；固定 cargo-deny 版本；demo 计时测试改为衡量修复去掉的那些请求。sha2 升至 0.11.3（0.11.2 已被撤回），taffy 升至 0.16.1。

## [34.5.0] - 2026-11-30

The figures right, the loops closed where they broke, and the readers bounded. Nothing stable is removed or redefined.

### Added

- **Where errors come from**: `show -f json`'s `byKind[]` has `throttled` and `gaveUp` (what `max-errors` counts, by
  kind), and `show --by -f json`'s rows their bytes sent and read. `show`'s head line says how many errors were
  retried or given up on.
- **Bytes read, against the baseline**: `check`'s text, comment and annotations and the app's History say it when it
  moved past a tenth and a MiB; said, not held (`max-transfer` holds it).
- **The app's History draws all four budgets** (requests and bytes out too) and a bytes-out trend; its failures
  count throttling.
- **`sonde endpoints remove ID`**, as the app removes one. With none configured, `endpoints test` tests what `run`
  records through; its next step follows what failed. A run whose keys the store refused says they are sonde's.
- **Next steps where a loop stopped**: a run written with `-o` names `verify` (the same command found its file
  there); `show`, `check` with nothing to hold, an import and the tour say what follows.

### Changed

- **A 5xx is not billed** (S3 bills none), and what a run leaves stored, a bucket's use and its unfinished uploads
  are priced at the vendor's storage price (R2, B2, Wasabi, Tigris; none on a store of one's own).
- A diagnosis the project keeps on purpose (`expect`) comes after the others; `check` says each finding once; a demo
  run's finding made of its times alone is not held.
- The Rust fixes are checked against object_store 0.14; the SDKs and stores CI runs on are current.

### Fixed

- **Two imports of one file at once** in the app could leave a copy that read as recorded here, its command started
  unasked.
- **The proxy** read a body past what it said it held, waited without end on a silent remote peer or TLS handshake,
  refused a large batch of deletes it could not read, and let a trial's rename take a key from outside its place.
- **Metadata readers**: an Iceberg table with thousands of snapshots, a folder linked twice at each level, a lakeFS
  repository of millions of entries and a log file that inflates past its size could exhaust memory.
- **The index** lost a change after a torn line, and could drop lines compacted without its lock or written by a
  newer sonde; a run written with `-o out.json` was counted as a run.
- The action read a broken trial as the program's failure; the app said "Retries 0" of a program's request and
  "Not met" for `untested`; `show`'s and `check`'s times, words and trial rows are the same everywhere.

### 中文

- 新增：`show -f json` 的 `byKind[]` 增加 `throttled` 和 `gaveUp`（按操作类型统计的、`max-errors` 所计的放弃数），`show --by -f json` 的每行增加收发字节数；`show` 首行说明错误中有多少重试成功、多少最终放弃。
- 新增：读出字节与基线相比变化超过一成且超过 1 MiB 时，`check` 的文本、评论、注解以及应用的历史都会说明；只说明，不卡 CI（`max-transfer` 负责卡）。
- 新增：应用历史画出全部四条预算线（含请求数和传出字节）及传出字节趋势；失败统计计入限流。
- 新增：`sonde endpoints remove ID`，与应用一致。未配置端点时，`endpoints test` 测试 `run` 实际使用的默认凭据；下一步建议随失败类型而定；存储拒绝签名密钥时，运行会说明那是 sonde 的密钥。
- 新增：闭环断开处补上下一步：用 `-o` 写出的运行给出 `verify`（原命令会因文件已存在而被拒）；`show`、无可检查内容的 `check`、导入和导览都会说明接下来做什么。
- 变更：5xx 不再计费（S3 不收）；运行留下的存储、桶占用和未完成上传按厂商的存储单价计（R2、B2、Wasabi、Tigris；自建存储为 0）。
- 变更：项目标为预期的诊断排在最后；`check` 每条发现只报一次；demo 运行中只靠耗时判断的发现不再卡 CI。
- 变更：Rust 修复代码改用 object_store 0.14 校验；CI 使用的 SDK 和存储均已更新。
- 修复：应用中同时导入同一文件两次，可能留下一份被当作本机录制的副本，其命令会不经确认而执行。
- 修复：代理会读入超出请求体自报长度的内容，对静默的远端连接或 TLS 握手无限等待，拒绝无法读取的大批量删除，并允许试验通过改名拿走其位置之外的对象。
- 修复：元数据读取：快照数以千计的 Iceberg 表、每层两次链接的目录、数百万条目的 lakeFS 仓库，以及解压后远超原大小的日志文件，都可能耗尽内存。
- 修复：索引在出现半行后会丢失下一条改动，在无锁或旧版本压缩时可能丢掉其他行；用 `-o out.json` 写出的文件会被当作运行。
- 修复：Action 把试验失败误当成程序失败；应用对程序请求显示"重试 0"，并把 `untested` 显示为"Not met"；`show` 和 `check` 的时间、用词和试验表在各处一致。

## [34.4.1] - 2026-11-29

A hardening release: what was documented now holds where it did not. No field, flag or word is added.

### Fixed

- **A table or manifest from a bucket cannot make gigabytes of itself**: a Snappy block may say at most what Snappy
  can make of it, a table's data blocks are read once each and in order, a table's entries and a SlateDB manifest's
  offsets are bounded by the file's size, and `layout --dir` walks a folder linked to itself once. Real tables are
  far inside these bounds.
- **No Iceberg data file is called an orphan when a manifest list or manifest did not read**, a path is mapped under
  the table's location only at a `/`, and its figures no longer overflow.
- **An unsigned aws-chunked control document sent with HTTP's chunked transfer** is held to its framing before any
  policy reads it, and the record keeps the document, not its framing.
- **A secret in an argument quoted whole** (`'--password=my secret'`, as a run's command quotes one with a space)
  is hidden whole in lists, notifications and a shared page's command; `share --redact` no longer names a trial's
  clean run by its file; a URL's password is redacted from every record; an `Authorization` with a comma after its
  scheme and a `/>` in a quoted XML attribute no longer keep a secret.
- **A run written elsewhere with `-o`** can be tried under faults in the app (its trials beside it, as
  `run --trial -o` keeps them) and is one of its program's runs in the History, which is reckoned as `check`
  reckons it.
- `show x.sonde` on a fresh runner no longer writes an index beside the file; `check` and the app read and keep a
  `-o` run's findings where `show` keeps them.
- The action's Baseline step reads the `config` input's sonde.toml, and a `run` that starts with `FOO=1` sets the
  variable instead of running `FOO=1`; replay maps a copy's `x-amz-copy-source-if-none-match`.

### 中文

- 修复：桶中的表或清单再也无法把自己膨胀成几个 GB：Snappy 块声明的长度不得超过 Snappy 能产生的上限，表的数据块按顺序且只读一次，表的条目和 SlateDB 清单的偏移量都以文件大小为界，`layout --dir` 对链接回自身的目录只遍历一次。真实的表远在这些界限之内。
- 修复：Iceberg 的清单列表或清单读取失败时，不再把任何数据文件判为孤儿；路径只在 `/` 处才映射到表的位置之下；各项数字不再溢出。
- 修复：通过 HTTP 分块传输发送的未签名 aws-chunked 控制文档，在任何策略读取之前就按其分帧校验，记录中保存的是文档本身而不是分帧。
- 修复：整体加引号的参数中的密钥（`'--password=my secret'`，运行的命令会这样给含空格的参数加引号）在列表、通知和分享页的命令中整体隐藏；`share --redact` 不再用文件名指出试验对应的原始运行；所有记录都会去掉 URL 中的密码；方案名后紧跟逗号的 `Authorization`，以及 XML 带引号属性中的 `/>`，不再漏出密钥。
- 修复：用 `-o` 写到别处的运行可以在应用中进行故障试验（试验结果放在它旁边，与 `run --trial -o` 一致），并作为其程序的一次运行出现在历史中，历史的计算方式与 `check` 一致。
- 修复：在全新的运行器上执行 `show x.sonde` 不再在文件旁写入索引；`check` 和应用都在 `show` 保存的位置读取和登记 `-o` 运行的发现。
- 修复：Action 的 Baseline 步骤读取 `config` 输入指定的 sonde.toml；以 `FOO=1` 开头的 `run` 会设置变量，而不是把 `FOO=1` 当作程序运行；回放会映射复制操作的 `x-amz-copy-source-if-none-match`。

## [34.4.0] - 2026-11-29

The app says what the command line says, and what 34.3.0 added holds where it did not. No command or flag is new;
nothing stable is removed or redefined.

### Added

- **The app's history says what CI says**: how often the latest run retried and how many requests the store
  throttled, against the baseline's; a run of no request is titled "nothing reached sonde"; the history's preview of
  the pull request's comment has the findings past `[check.findings]` and the retried line, as `check` writes them.
- **Trials from the history start with the ones that did not survive**, the rest left unticked.
- **A tested endpoint says what to do next** in the app, as `endpoints test` does.
- `show -f json`'s `verify` keeps a trial's `--same-place` with its `--fault`s, and `run --trial`'s "after a change"
  line has it too: the command records the trial again as it was run.

### Fixed

- **`check --init` of a command with a line break** wrote a sonde.toml `check` could not read; **of a run of no
  command** (a proxy left listening) it was refused as a file imported.
- **Retries the SDK numbered**: a retry was found only under the next number, so one that skipped a number was
  missed, one attempt could be the retry of two failures, and a number at its largest could overflow. Within one
  call each failure links to the next attempt under a number no lower, each attempt to one failure; different calls
  never link.
- **Errors against the baseline** in the comment counted every failed attempt, a 503 retried into a 200 too; they
  are the requests given up on, as `max-errors` counts.
- A finding's entry in the comment is written as `sonde.toml` reads it (quotes and control characters escaped).
- The app offered "Copy as expected" for a replay or an import, which `check` holds to nothing, and hid it for
  `logs of …` runs, which it holds; its next step after a fix says the same as `show`.
- README says how many probes run (50 of 52; two need a bucket of their own).

### 中文

- 新增：应用的历史与 CI 说法一致：显示最近一次运行的重试次数和被存储限流的请求数，并与基线对比；没有录到任何请求的运行标题为"没有请求到达 sonde"；历史中 PR 评论的预览包含超出 `[check.findings]` 的发现和重试行，与 `check` 写出的一致。
- 新增：从历史发起试验时，默认只选中未通过的试验，其余不勾选。
- 新增：应用中测试端点后会说明下一步，与 `endpoints test` 一致。
- 新增：`show -f json` 的 `verify` 会保留试验的 `--same-place` 和 `--fault`，`run --trial` 的"改完后"一行也包含它：命令会按原样重新录制试验。
- 修复：对含换行的命令执行 `check --init` 会写出 `check` 无法读取的 sonde.toml；对没有命令的运行（一直监听的代理）会被当作导入的文件拒绝。
- 修复：SDK 编号的重试：此前只在下一个编号中寻找重试，次数跳号时会漏掉，一次尝试可能被算作两次失败的重试，编号达到上限时可能溢出。现在同一调用中，每次失败关联到编号不更低的下一次尝试，每次尝试只对应一次失败；不同调用之间从不关联。
- 修复：评论中"与基线对比"的错误数此前计入每次失败的尝试（包括重试后成功的 503）；现在是最终放弃的请求数，与 `max-errors` 一致。
- 修复：评论中发现的条目按 sonde.toml 的读法写出（引号和控制字符会转义）。
- 修复：应用此前对回放或导入的运行提供"复制为预期"（`check` 不会据此判断），却对 `logs of …` 运行隐藏它（`check` 会据此判断）；修复后的下一步说明与 `show` 一致。
- 修复：README 说明实际运行的探测数量（52 个中运行 50 个；两个需要独立的桶）。

## [34.3.0] - 2026-11-28

Each command that ends at what it found now says what to do next, CI says what a run went through to pass, and
production known only by its logs has its loop. No command or flag is new; nothing stable is removed or redefined.

### Added

- **What a run went through to pass, in CI**: `check`'s text, the pull request's comment and its annotations say
  how often requests were retried and how many the store throttled (503 SlowDown, 429), against the baseline's. A
  run point (`check -f json`) has `retries` and `throttled`.
- **The pull request's comment names each finding past `[check.findings]`**: which, where its requests came from,
  and what to do (fix it, or give it its count or `expect` it), as the annotation on its line says.
- **A `next:` line where a command ended at what it found**: `endpoints test` (on a failure what to look at, on a
  success how to hold the store to S3 or to your program), the probes (replay a run of your program there), `bucket
  uploads` (the dry runs of `abort-uploads` and `lifecycle`), replay (how much of what the program relies on holds,
  and what a difference means). A shared page's diagnosis says how to see the change work and how to `expect` it.

### Changed

- **`check --init` of a file imported is refused** (64), saying the loop: `sonde import s3://BUCKET/PREFIX` makes
  each pass a run of program `logs of …` that `check` holds. It wrote a sonde.toml no later run was held to.
- Maven's cache in CI is restored from the last one when a pom changes, so a new SDK is fetched alone.

### Fixed

- **`import s3://` knows the logs' times are to the second**, as an import of the file does: no waiting made up, and
  a write read back is said as not known whether it was conditional; `check --init` counts it instead of holding it as
  a fault no log can clear.
- CloudTrail's user agent is read without its brackets (`from boto3 1.34`, not `[boto3 1.34`); replay's cleanup no
  longer says it removed what "the bucket keeps"; two probes that need a bucket of their own say they never run.

### 中文

- 新增：CI 会说明运行为了通过经历了什么：`check` 的文本、PR 评论和注解中给出请求重试次数和被存储限流的请求数（503 SlowDown、429），并与基线对比。`check -f json` 的运行点增加 `retries` 和 `throttled`。
- 新增：PR 评论会逐条列出超出 `[check.findings]` 的发现：是哪一条、请求来自哪行代码，以及怎么处理（修复它，或登记它的数量，或用 `expect` 视为预期），与代码行上的注解一致。
- 新增：命令在给出结果后会补一行 `next:` 说明下一步：`endpoints test`（失败时该检查什么，成功时如何用 S3 行为或你的程序来检验这个存储）、探测（在该存储上回放你的程序的运行）、`bucket uploads`（`abort-uploads` 和 `lifecycle` 的试运行命令）、回放（程序依赖的行为有多少成立，以及差异意味着什么）。分享页上的诊断会说明如何验证修改生效，以及如何用 `expect` 保留。
- 变更：对导入的文件执行 `check --init` 会被拒绝（64），并说明正确的循环：用 `sonde import s3://BUCKET/PREFIX` 导入，每次导入都是程序 `logs of …` 的一次运行，`check` 会据此判断。此前它会写出一个不会作用于之后任何运行的 sonde.toml。
- 变更：CI 中 Maven 缓存在 pom 变化时会从上一份恢复，新 SDK 只需单独下载。
- 修复：`import s3://` 现在知道日志时间只精确到秒，与导入文件时一致：不再凭空算出等待时间，读后写回的发现会说明无法判断是否带条件；`check --init` 会把它记为数量，而不是当作日志永远无法消除的故障。
- 修复：读取 CloudTrail 的用户代理时去掉方括号（显示 `from boto3 1.34`，而不是 `[boto3 1.34`）；回放的清理说明不再自相矛盾；两个需要独立桶的探测会说明它们永远不会运行。

## [34.2.0] - 2026-11-28

What the app's charts read of a run is in `show -f json`, retries are counted as the SDK numbered them, and each
loop ends with its next step: a CI failure on its line, a trial's faults in `verify`. No command or flag is new;
nothing stable is removed or redefined.

### Added

- **`show -f json` has `signals`**: failures by kind (throttled, client, server, transport, injected), retries, the
  requests given up on (`errors.gaveUp`, what `check`'s `max-errors` counts; `summary.errors` counts every failed
  attempt), the most in flight and when, the wait for the first byte against the rest by kind, body sizes and MiB/s,
  every status and when, and each prefix's busiest second against S3's limit. `waiting.byKind[]` has `p99Ms`.
- **A trial says its next step**: `run --trial` ends with `after a change: sonde run --fault S -- …` for what did
  not survive, and `show`'s `verify` carries the same `--fault`. A program's first `run` with a plan ends with what
  to do next.

### Changed

- **Retries are counted as the SDK numbered them** (`amz-sdk-invocation-id`, `amz-sdk-request: attempt=N`): a
  retry after a long backoff is one, a second call soon after a failure is not. Requests no SDK numbered are read by
  their times, as before.
- **`check --init` writes the program its file is for** (`[program]`), so `check` holds that program's runs and not
  whichever program last ran in the folder. A run that failed or sent nothing is never told to tighten
  `[check.findings]`.
- **In CI, a finding that grew or is new is annotated on the line that sent it**, titled as what it is, with the fix
  or the count to keep it on purpose.
- **The app can make a run written with `-o` its program's baseline**, as `check --set-baseline` always could: the
  words that refused it ("Written outside sonde's runs folder (-o): only a run in it can be the baseline") are gone.
- With no endpoint and no AWS credentials, the error also offers `sonde run --demo`.
- Native Shell 0.7.2 (smoother charts on Linux and macOS, Windows' HiDPI input), current crates, and the SDKs the
  smoke programs and fix checks are held to (boto3 1.44.13, Go S3 1.116.2, JavaScript 3.1179.0, Java 2.59.11).

### Fixed

- **`show` of a run in a folder sonde keeps nothing in leaves nothing beside it**: a file someone sent, or a test's
  fixtures, got an `.index.jsonl` with counts and the program's history.

### 中文

- 新增：`show -f json` 增加 `signals`：按类别的失败数（限流、客户端、服务端、传输、注入）、重试次数、最终放弃的请求（`errors.gaveUp`，即 `check` 的 `max-errors` 所统计的；`summary.errors` 统计每一次失败的尝试）、峰值并发及出现时间、各类请求的首字节等待与其余耗时、请求体大小分布与 MiB/s、每个状态码及其出现时间、各前缀最忙一秒相对 S3 限额的比例。`waiting.byKind[]` 增加 `p99Ms`。
- 新增：试验会说明下一步：`run --trial` 结尾给出 `after a change: sonde run --fault S -- …`，重新试验未能挺过的故障；`show` 的 `verify` 也带上相同的 `--fault`。程序首次 `run` 若有修改计划，结尾会说明下一步怎么做。
- 变更：重试次数按 SDK 自己的编号统计（`amz-sdk-invocation-id`、`amz-sdk-request: attempt=N`）：退避很久之后的重试仍算重试，失败后紧接着的另一次调用不算。SDK 未编号的请求仍按时间判断。
- 变更：`check --init` 会写入该文件所对应的程序（`[program]`），`check` 因此只判这个程序的运行，而不是目录里最后跑的那个。程序失败或没有发出请求的运行，不再提示收紧 `[check.findings]`。
- 变更：CI 中变多或新出现的发现会标注在发出请求的那行代码上，标题说明是哪种情况，并给出修复方式，或在有意保留时如何登记数量。
- 变更：桌面应用可以把用 `-o` 写出的运行设为程序的基线，与 `check --set-baseline` 一致；原先拒绝的提示语已移除。
- 变更：没有配置端点也没有 AWS 凭证时，报错会同时建议 `sonde run --demo`。
- 变更：升级到 Native Shell 0.7.2（Linux 和 macOS 上图表更流畅，修复 Windows 高分屏输入），更新各依赖 crate，以及冒烟测试和修复代码检查所用的 SDK 版本（boto3 1.44.13、Go S3 1.116.2、JavaScript 3.1179.0、Java 2.59.11）。
- 修复：对 sonde 不维护索引的目录中的运行执行 `show`，不再在文件旁边留下任何东西：此前别人发来的文件或测试夹具旁会多出带统计和程序历史的 `.index.jsonl`。

## [34.1.2] - 2026-11-28

### Fixed

- **A run recorded with `-o` opens in the app where it is**: `sonde show --app`, a drop or the system's Open copied
  it in as an import, which was from elsewhere (Run again asked first) and listed twice. A file another run or person
  put at that path is still imported as one from elsewhere.
- **Redaction reads what the proxy accepts**: an `Authorization` whose SigV4 parameters are parted by spaces alone,
  or whose scheme is followed by a tab, kept its signature; so did a session token in `<sts:SessionToken>` or in an
  element with attributes.
- **An aws-chunked body ends at its last chunk**: bytes after it were held in memory however many came (and, unsigned,
  sent to the store); they are now refused as `InvalidRequest`. A control document sent as unsigned aws-chunked
  (`DeleteObjects`) is read as the document it holds: `no-delete` no longer refuses a run's own batch, and the record
  keeps the document, not its framing. A second `Transfer-Encoding` or `x-amz-trailer` line is read too.
- **The runs folder's index keeps a replay's reliances when it is compacted**, and is compacted only when most of it
  is stale: with twenty runs or so it was written again on every change.
- **A scenario named as hex reads (`dead503`) is its run's name** in what a run leaves: read as an id, its trial
  broke.
- **A listing's later pages are told one way everywhere**: an empty `?marker=` is a first page, `start-after` a later
  one, and ListObjectVersions' pages are not taken as sendable at once.
- A listing a trial hid a write from says how many keys it listed, as every listing does; a record's URL with no path
  has none; a `docker run` option that takes a value (`--pids-limit 100`) is no longer taken for the image.

### 中文

- 修复：以 `-o` 录制的运行在桌面应用中原地打开：此前 `sonde show --app`、拖放或系统「打开」会把它复制为导入文件，被当作外来运行（「再次运行」需先确认），且在列表中出现两次。若该路径上已换成别的文件，仍按外来文件导入。
- 修复：脱敏与代理接受的格式一致：SigV4 参数仅以空格分隔、或认证方案后跟制表符的 `Authorization` 曾保留签名；`<sts:SessionToken>` 或带属性的元素中的会话令牌也曾漏掉。
- 修复：aws-chunked 请求体在最后一个分块处结束：其后的字节曾被无限制地留在内存中（未签名时还会发给存储），现在以 `InvalidRequest` 拒绝。以未签名 aws-chunked 发送的控制文档（如 `DeleteObjects`）按其中的文档读取：`no-delete` 不再拒绝运行删除自己创建的对象，记录中保存的是文档本身而不是分块格式。第二行 `Transfer-Encoding` 或 `x-amz-trailer` 也会被读取。
- 修复：运行目录索引压缩时保留回放的依赖结论，且只在大部分内容过期时才压缩：此前约二十个运行后，每次变更都会重写整个索引。
- 修复：名字形如十六进制的场景（如 `dead503`）在「运行留下的对象」中按运行名识别：此前被当作 ID，导致试验判为失败。
- 修复：各处对列表后续分页的判断统一：空的 `?marker=` 视为第一页，`start-after` 视为后续页，ListObjectVersions 的分页不再被当作可以并发发送。
- 修复：被试验隐藏写入的列表请求也记录列出的键数；没有路径的记录 URL 不再被误读出路径；`docker run` 中带参数的选项（如 `--pids-limit 100`）不再被当作镜像名。

## [34.1.1] - 2026-11-27

### Fixed

- **A run recorded with `-o` is this machine's again**: 34.1.0 read callers' lines (`diagnoses[].at[].code`) only for
  runs in the runs folder, so the agent's loop (`run -o before.sonde`, then `show before.sonde -f json`) lost them,
  and the app took such a run for one from elsewhere. It is this machine's while the file at its path is the one
  sonde wrote: a copy, another file put there, or a runs folder that lost its index is still from elsewhere.
- **A trial reads a run's name nowhere inside a UUID, a date or an id** one run writes: a project scenario named like
  `b` or `ff` read as part of one, and what the run left differed from the clean run's.
- **`no-delete` keeps what a run made from its records as it does live**: a text key such as `%25FF` (the key `%FF`)
  made in a trial's clean run is the trial's to remove too.
- **Small files' saving (`obs.small`) is said as at most**: a PUT's first byte comes once its body is sent, so its
  upload is part of what is counted (under 64 KiB, a small part). 34.1.0 said it counted round trips alone.

### 中文

- 修复：以 `-o` 录制的运行重新被视为本机录制：34.1.0 只为运行目录中的运行读取调用处源码（`diagnoses[].at[].code`），导致代理工作流（`run -o before.sonde` 再 `show before.sonde -f json`）拿不到源码，桌面应用也把这类运行当作外来文件。现在只要该路径上的文件仍是 sonde 写下的那一份，就视为本机录制；副本、被替换到该路径的文件，或索引丢失的运行目录，仍按外来处理。
- 修复：试验不再在 UUID、日期或 ID 内部识别运行名：名为 `b`、`ff` 这类的项目场景曾被当作其中一部分，使运行留下的对象与正常运行不一致。
- 修复：`no-delete` 从记录重建「本次运行创建的对象」时与实时判断一致：试验正常运行中创建的文本键（如 `%25FF`，即键 `%FF`）在试验中也可删除。
- 修复：小文件的节省时间（`obs.small`）改为说明是上限：PUT 的首字节在请求体发送完之后才返回，因此其中包含上传时间（64 KiB 以下占比很小）。34.1.0 称只计往返时间，有误。

## [34.1.0] - 2026-11-26

What a run's file, a request's trailer or a mask claims is no longer taken on its word, and the GitHub Action's
first run passes. Fixes where documented behaviour did not hold; no command, flag, field or exit code is new.

### Fixed

- **`no-delete` holds against an aws-chunked trailer**: a trailer of a body read whole went on to the store as a
  header the policy never saw (`x-amz-bypass-governance-retention`), signed. Only the checksums `x-amz-trailer` names
  go on now. A signed aws-chunked body that says 0 bytes has its framing read before anything is sent: one cut short
  or longer than said makes no object. A key that is not UTF-8 is never one the run made (its record reads as the
  text `%FF` would).
- **Redaction does not take a mask for proof**: a value holding `…` (a metadata value echoed in a
  `SignatureDoesNotMatch` body, beside a session token), or an `Authorization` holding `«redacted»` beside its
  signature, was kept whole. A run's file is redacted again as it is written.
- **A run's folder is used only when it is one on this machine**: a share, a device or NT path (`\\host\share`,
  `\\?\GLOBALROOT`) in a run's file is never listed, read or given to git (Windows reached the host when a run was
  opened). `show -f json` reads callers' lines (`code`) only for a run recorded here, and a runs folder whose index
  is lost or unreadable holds no run the app starts unasked. The demo's *Apply and run again* plays the demo's own
  job, for a run recorded here only.
- **The app aborts only uploads as planned**, as `bucket abort-uploads --yes` does, and imports a file as a stream,
  as `sonde import` does.
- **A trial reads what a run leaves however the program spells the run's name** (`lost_answer`, `LostAnswer`),
  never `clean` as a shorter name in it; a rename moves an object; a delete of one version, or one sonde refused on a
  lost race, takes nothing away. Each had read an output as never written (broke). A project scenario that is part
  of `clean` (`lean`) is refused (exit 64). An Iceberg metadata file named by a UUID alone is no commit.
- **`noiseMs` keeps half of `check`'s room at three runs and more**: a fourth run narrowed a 10 s program's band
  from 525 to 40 ms, and runs alike gave 0. Small files' saving (`obs.small`) counts round trips, as small reads' does.
- **Iceberg**: position-delete rows are not live records, and *Data files* counts data files only.
- **Copied commands**: one longer than cmd.exe reads in one line (8191 characters) is not copied for cmd, which
  would run what is left of it; copy it for PowerShell.
- **The GitHub Action's first run** (a new repository or branch, a tag's release) failed with exit 64 before it
  could keep the run the next one compares with: with no baseline found it now checks with `--baseline auto`,
  unless `sonde.toml`'s `[check]` names one. Outputs are read as GitHub reads them with CRLF too.

### 中文

不再轻信运行文件、请求 trailer 或掩码自己的说法，GitHub Action 的首次运行也能通过。均为修复文档承诺未兑现之处；没有新增命令、选项、字段或退出码。

- 修复：`no-delete` 不再被 aws-chunked 的 trailer 绕过：整体读取的请求体的 trailer 曾作为请求头（如 `x-amz-bypass-governance-retention`）未经策略检查、带签名地发往存储；现在只转发 `x-amz-trailer` 声明的校验和。声明 0 字节的带签名 aws-chunked 请求体会先校验分块格式再发送：被截断或超长的不会生成对象。非 UTF-8 的键不再算作本次运行创建的对象。
- 修复：脱敏不再把掩码当作已脱敏的证明：含 `…` 的值（如 `SignatureDoesNotMatch` 回显的元数据旁边的会话令牌）、签名旁带有 `«redacted»` 的 `Authorization` 曾被原样保留。运行文件写入时会再次脱敏。
- 修复：运行文件中的工作目录只有在本机时才会使用：共享路径、设备或 NT 路径（`\\host\share`、`\\?\GLOBALROOT`）不会被列出、读取或交给 git（Windows 上打开运行时曾会连接该主机）。`show -f json` 只为本机录制的运行读取调用处源码（`code`）；运行目录的索引丢失或不可读时，应用不会不经确认启动其中任何运行。演示的「应用并再次运行」只运行演示自己的作业，且只对本机录制的运行提供。
- 修复：应用只中止与计划一致的分片上传（与 `bucket abort-uploads --yes` 相同），并以流式方式导入文件（与 `sonde import` 相同）。
- 修复：试验读取运行留下的对象时，无论程序如何拼写运行名（`lost_answer`、`LostAnswer`）都能识别，也不再把 `clean` 当作其中更短的名字；重命名会移动对象；删除某个版本、或被 sonde 以竞态失败拒绝的删除，不会移除对象。此前这些情况会把输出误判为从未写入（broke）。属于 `clean` 一部分的项目场景名（如 `lean`）会被拒绝（退出码 64）。仅以 UUID 命名的 Iceberg 元数据文件不再被当作提交。
- 修复：三次及以上运行时 `noiseMs` 至少保留 `check` 余量的一半：此前第四次运行会让 10 秒程序的噪声带从 525 ms 缩到 40 ms，完全相同的运行得到 0。小文件的节省（`obs.small`）与小读取一样只计往返时间。
- 修复：Iceberg 的位置删除行不再计入存活记录，「数据文件」只统计数据文件。
- 修复：复制命令时，超过 cmd.exe 单行上限（8191 字符）的命令不再生成 cmd 版本（cmd 会执行被截断后的剩余部分）；请复制 PowerShell 版本。
- 修复：GitHub Action 的首次运行（新仓库、新分支、tag 触发的发布）曾在保存下次比较所需的运行之前以退出码 64 失败；现在找不到基线时会以 `--baseline auto` 检查，除非 `sonde.toml` 的 `[check]` 指定了基线。读取输出时也像 GitHub 一样处理 CRLF。

## [34.0.0] - 2026-11-26

sonde reads what a run leaves in the store, not only what its requests show: a trial holds a run to it, and `show`
says when a run leaves other objects than the run before. No command, flag or screen is new.

### Changed

- A trial holds a run to what it leaves in the store, not only to what its requests show: an output the clean run
  leaves that the run wrote none of, where it exited as the clean run does, is **broke** (*2 objects the clean run
  leaves were never written*). A program that gives up a read, skips its output and exits 0 was *degraded*.
  ([trials](docs/trials.md#how-results-are-read): what a run leaves, and what that does not say.)
- `show` says when a run leaves other objects in the store than the run before (`leaves 2 objects fewer, 1 of a
  kind it no longer writes than the run before`, `since.change.left` in JSON), and nothing when it leaves the same:
  a fix that changes how a program reads should not change what it writes.
- The demo's fixed job writes its export where the job always wrote it.

### 中文

sonde 不仅看请求，也看一次运行在存储中留下了什么：试验据此判定，`show` 在前后两次运行留下的对象不同时会说明。没有新增命令、选项或界面。

- 变更：试验不仅看请求，也看运行在存储中留下了什么：正常运行会留下、而本次运行一个也没写的输出，且退出码与正常运行相同，判为 **broke**（*正常运行会留下的 2 个对象没有写入*）。放弃读取、跳过输出并以 0 退出的程序此前只判为 *degraded*。
- 变更：当一次运行在存储中留下的对象与上一次不同时，`show` 会说明（JSON 中为 `since.change.left`），相同时不说：只改变读取方式的修复不应改变写入的内容。演示中修复后的作业把导出写在原来的位置。

## [33.0.0] - 2026-11-26

A hardening release. A run's file from someone else is believed about nothing it could abuse: it starts no command
unasked, reads no file outside its folder, and steers no copied command. A trial cannot write a commit twice or run
over shared data unasked, `no-delete` protects what stood before the run, the fix code sonde prints is compiled, and
a terminal's `--yes` confirms the plan its dry run showed.

### Changed

What breaks, and why this is a major:

- **`run --trial` refuses a writing program whose runs would share one place** (exit 77, after the clean run and
  before any fault): put `{trial}` in a path, read `SONDE_TRIAL`, or pass the new `--same-place`. A program that
  reads `SONDE_TRIAL` is held to the keys naming its run. The app asks the same. The demo store is exempt.
- **`bucket abort-uploads --yes` and `bucket lifecycle --yes` run the plan their dry run kept** (10 minutes, once,
  mode 0600 in the data folder), and nothing without one: exit 77. Run the dry run first; `--plan ID` holds `--yes`
  to one dry run. A bucket changed since (a listed upload gone or written to, another lifecycle configuration) is
  left untouched, exit 77; an upload begun since is left and said.
- **`no-delete` protects what stood before the run**: overwriting an object no longer makes it deletable; only keys
  proven created in the run are (a conditional create, a 404 seen first, a version id). It also refuses bucket and
  foreign-object ACLs, the public access block, ownership controls, turning a legal hold off and bypassing governance
  retention.
- **`lost-race` no longer sends the write it answers 412**: a writer that re-reads its log commits once instead of
  twice, and the next number is held until the lost one stands. A trial that makes more commits in a table's log
  than the clean run is `broke`; an error after a failed write no longer counts as its retry.
- **Figures redefined in `-f json`**: `atOnce.savesMs` is what the requests a diagnosis leaves save, not all of
  them; `time.transferMs` is each request's part of the waiting, never latencies added up; small reads packed into
  shards save their round trips, not the time their bytes took to move; `noiseMs` is the band two runs differ
  within (from the range of up to five runs alike, two or three runs never under what `check` allows), and a move
  of the band or less is `withinNoise`.
- **A finding's count of 100 or more is as much within a hundredth**, in the fix loop and `[check.findings]`;
  smaller counts stay exact.
- **Identity rules 6**: a finding about its bucket with objects in several buckets names each
  (`obs.small|data,logs`) and stays one finding as buckets come and go; `…|/` entries in `sonde.toml` still match,
  and single-bucket identities are unchanged.
- **Probes**: a conditional-write probe (and `express.append`) stays **fail** when data was written or deleted
  against its condition, even if another step answered 501. `version.id-format` passes any unique, URL-ready
  version id (AWS ids with `-`, UUIDs, numbers); the shape is a note and no longer exit 2. A URL's port no longer
  makes an endpoint MinIO or Ceph (an endpoint added without a vendor at `:9000` is `other`).
- An `aws-chunked` upload is held to the payload length it said: one cut short, never ended or longer than said is
  answered 400 (`IncompleteBody`, `InvalidRequest`, `RequestTimeout`) and the store keeps no object of it.
- A key reaches the store byte for byte as the program wrote it (`a%2Fb`, `%FF`, `a//b`, `.` and `..`), signed as
  the store reads it; a key that is not UTF-8 is no longer recorded or sent as another key.
- Exit 77 is "refused before anything was changed"; exit 70 also covers a change made whose outcome the audit log
  could not take (said on stderr, and in the app).
- Run again on a run that does not say where it ran runs in the home folder.

### Added

- `sonde run --same-place`; `--plan ID` on `bucket abort-uploads` and `bucket lifecycle`.
- A run says how it was recorded (`pathStyle`, `caFile`, `tls`, `policy` in its header, each optional), and
  `sonde show`'s `verify` says `--path-style`, `--ca-file`, `--tls` and `--policy` again.
- RustFS is a vendor (`rustfs`); a probe run names the store that answered (by its `Server` header or error body).
- Programs on the AWS SDK for Rust get fixes in its own API (`fix.sdk` `rust-aws`).
- Paimon snapshots and schemas and Hudi timelines are commit logs for `lost-race`.
- `sonde layout` reads Iceberg v3 deletion vectors (one Puffin file counted once, deleted rows taken from the live
  records) and the statistics files the metadata lists.
- "Copy as aws cli" and "Copy as curl" are written for the shell they are pasted into: sh, PowerShell on Windows,
  cmd.exe through the bridge.

### Fixed

- A run opened from a file, a drop or a link starts nothing on Run again or Try under faults until its exact
  command and folder, shown whole, are confirmed; the app's bridge refuses otherwise.
- A command is never shown with what it runs hidden: `TOKEN="$(…)"` is shown whole, and control, line-break and
  text-direction characters are written as `⟨U+…⟩`.
- `sonde show` reads a caller's line of code only from program source inside the folder the run ran in (no
  absolute paths, `..`, links out, settings files, devices or network paths).
- A copied command cannot be steered by a run's values: built as an argv, each value one argument that is never an
  option, only `http`/`https` URLs, control and BiDi characters left out.
- A run's file redacts whatever it is given to write: an imported HAR's error bodies and presign parameters are
  masked as a recording's are. Redacted too: `x-amz-s3session-token`, `<StringToSign>`, a session's
  `<SessionToken>`, `<SecretAccessKey>` and `<AccessKeyId>`.
- A failing `credential_process` is reported by its exit status, never by what it printed; a recorded program's
  `500 SondeCredentials` and its run say no more. The DuckDB CLI's init file is created with mode 0600.
- `sonde share --redact` turns ids made of digits (account ids, IP addresses, grouped numbers) into tokens and no
  longer names the compared run's file.
- A replay aborts every unfinished multipart upload under its prefix, not only the first 1,000. Probe cleanup
  always lists objects as well as versions, page by page. A listing whose store hands the same marker back ends
  instead of running for ever.
- The fix code sonde prints is checked as code in every language (parsed everywhere; compiled against each SDK in
  CI): Java `fromString`, Go's cache and cancelled context, JS trailing newline and unread bodies, listings' later
  pages, an upload's parts numbered from 1 and completed with each part's ETag, `object_store`'s `.into()`.
- A key or range the program writes after reading it gets a cache that drops its copy on each write, not
  `@lru_cache` or a map kept for the run.
- Two tables of one format written at once are each their own commits in `show`. A Parquet file under a `data/`
  folder is no longer taken for Iceberg's by its path.
- `sonde layout` on SlateDB: SSTs kept by a checkpoint whose manifest is older than the newest 500 are no longer
  orphans; when that manifest cannot be read, orphans are said unknown.
- `sonde import FILE|FOLDER` reads its source as a stream (544 MiB of CloudTrail text in 18 MiB of memory); `show`,
  `check` and the import's summary no longer hold the recorded program's output.
- A request body that stops part way is answered after the idle limit instead of being waited for.
- The schemas describe fields the outputs already wrote (`bucket size` `byMonth`, `runs` `unreadable`, `show`
  `since.unsaved`, a trial verdict's figures, `check`'s `change`, a layout's `issues`), and the schema test reads
  every `-f json` output as closed, both ways.
- `run --listen` takes Ctrl-C from the moment it says so.
- The GitHub Action: an output holds any value (a newline starts no output of its own), a glob in `run` is expanded
  without `eval`, only a run that succeeded is a baseline, and a run whose program failed is not kept as one.
- The packaged desktop app is stripped of symbols. `LICENSE` is the Apache-2.0 text as published.

### 中文

一次加固版本。来自他人的运行文件不再被轻信：未经确认不启动命令，不读取其文件夹之外的文件，也左右不了复制出的命令。试运行不会重复提交，也不会未经同意在共享数据上运行；`no-delete` 保护运行之前已有的对象；sonde 打印的修复代码经过编译检查；终端里的 `--yes` 只确认其试运行展示过的计划。

- 变更（不兼容）：`run --trial` 拒绝每次运行都写同一位置的写入型程序（退出码 77，在正常运行之后、任何故障之前）：在路径中加入 `{trial}`、读取 `SONDE_TRIAL`，或使用新的 `--same-place`。读取 `SONDE_TRIAL` 的程序只能写带有本次运行名的键。应用内同样需要确认；演示存储除外。
- 变更（不兼容）：`bucket abort-uploads --yes` 与 `bucket lifecycle --yes` 只执行其试运行保存的计划（10 分钟内、仅一次、数据目录中权限 0600），未先试运行则拒绝：退出码 77。`--plan ID` 使 `--yes` 只确认指定的那次试运行。试运行后桶有变化则不作任何更改，退出码 77；其后新开始的上传保持不动并予以说明。
- 变更（不兼容）：`no-delete` 保护运行之前已有的对象：覆盖已有对象不再使它可被删除，只有能证明是本次运行创建的键才可以（条件创建、先见到 404、带版本号）。还拒绝存储桶和他人对象的 ACL、公共访问阻止、所有权控制、关闭合法保留以及绕过治理保留。
- 变更：`lost-race` 不再把它答复 412 的写入发给存储：重新读取日志的写入者只提交一次；在丢失的编号存在之前，下一个编号会被挡住。表日志里的提交比正常运行多时判为 broke；失败写入之后的错误不再算作它的重试。
- 变更：`-f json` 中重新定义的数字：`atOnce.savesMs` 只算诊断留下的请求；`time.transferMs` 按各请求分摊到的等待时间计算；小对象合并成分片节省的是往返时间；`noiseMs` 是两次运行之间的差异带，变化不超过该带即 `withinNoise`。
- 变更：发现项的计数达到 100 及以上时，相差不超过百分之一视为不变；较小的计数仍按精确值比较。
- 变更：标识规则 6：涉及多个存储桶的发现项在标识中列出每个桶（`obs.small|data,logs`），桶增减时仍是同一发现项；`sonde.toml` 中原有的 `…|/` 条目仍然匹配，单桶标识不变。
- 变更：探测：条件写入探测（以及 `express.append`）在数据被违反条件写入或删除时保持 **fail**，即使另一步返回 501。`version.id-format` 接受任何唯一且可直接用于 URL 的版本 ID，格式只作说明，不再导致退出码 2。URL 的端口不再把端点判为 MinIO 或 Ceph。
- 变更：`aws-chunked` 上传须与其声明的有效载荷长度一致：被截断、未结束或超出声明长度的请求返回 400，存储端不会留下对象。
- 变更：键按程序写出的字节原样到达存储端（`a%2Fb`、`%FF`、`a//b`、`.` 与 `..`）；非 UTF-8 的键不再被记录或发送成另一个键。
- 变更：退出码 77 表示“在任何更改之前被拒绝”；退出码 70 也包括更改已完成但审计日志未能写入结果。对未记录运行目录的运行执行“再次运行”时，在主目录中运行。
- 新增：`sonde run --same-place`；`bucket abort-uploads` 与 `bucket lifecycle` 的 `--plan ID`。
- 新增：运行文件记下其录制方式（`pathStyle`、`caFile`、`tls`、`policy`），`sonde show` 的 `verify` 会重新给出相应选项。
- 新增：RustFS 成为独立厂商（`rustfs`）；探测结果以实际应答的存储命名。使用 AWS SDK for Rust 的程序得到其自身 API 的修复（`rust-aws`）。Paimon 的 snapshot、schema 和 Hudi 的 timeline 是 `lost-race` 的提交日志。
- 新增：`sonde layout` 能读取 Iceberg v3 的删除向量以及元数据列出的统计文件。“复制为 aws cli”和“复制为 curl”按所粘贴的 shell 书写（sh；Windows 上为 PowerShell）。
- 修复：从文件、拖放或链接打开的运行，在“再次运行”或“在故障下试运行”时，须先完整显示并确认其确切命令和文件夹才会启动；否则应用的桥接层拒绝执行。
- 修复：显示命令时不再隐藏它会执行的内容：`TOKEN="$(…)"` 完整显示，控制字符、换行和文字方向字符写作 `⟨U+…⟩`。
- 修复：`sonde show` 只从运行所在文件夹内的程序源文件读取调用处的代码行。
- 修复：复制出的命令不再受运行记录中值的摆布：先构造 argv，每个值是一个绝不会被当作选项的参数，只接受 `http`/`https` URL，控制字符与双向控制字符被去掉。
- 修复：运行文件对写入的任何记录都会脱敏：导入的 HAR 与录制时一样被遮蔽；新增脱敏 `x-amz-s3session-token`、`<StringToSign>` 及会话的令牌与密钥。
- 修复：`credential_process` 失败时只报告退出状态，不再包含其输出。DuckDB CLI 的 init 文件以 0600 权限创建。
- 修复：`sonde share --redact` 将由数字组成的标识（账号 ID、IP 地址）替换为令牌，并且不再显示对比运行的文件名。
- 修复：重放会中止其前缀下所有未完成的分段上传，而不只是前 1,000 个；探测清理总是同时列出对象和版本并逐页处理；存储重复返回同一分页标记时列举会结束。
- 修复：sonde 打印的修复代码在每种语言中都作为代码检查（处处解析，CI 中对各 SDK 编译）：Java `fromString`、Go 的缓存与被取消的 context、JS 的行尾换行与未读响应体、列表的后续分页、分片从 1 编号并带上每个分片的 ETag。
- 修复：程序读取后又自己写入的键或范围，其修复是每次写入即丢弃副本的缓存，而不是整个运行期间保留的 `@lru_cache` 或 map。
- 修复：同时写入的两张同格式的表在 `show` 中各自成为自己的提交；`data/` 目录下的 Parquet 文件不再仅凭路径被当作 Iceberg 的数据文件。
- 修复：`sonde layout` 对 SlateDB：由早于最新 500 个 manifest 的检查点保留的 SST 不再被报为孤儿文件。
- 修复：`sonde import FILE|FOLDER` 以流的方式读取来源（544 MiB 文本只需 18 MiB 内存）；`show`、`check` 不再把被记录程序的输出保存在内存中。
- 修复：中途停止发送的请求体在空闲超时后即得到应答，不再无限等待。
- 修复：JSON Schema 补全了输出中已有的字段，schema 测试以封闭方式双向校验每个 `-f json` 输出。
- 修复：`run --listen` 从它说明之时起就能响应 Ctrl-C。
- 修复：GitHub Action：输出可包含任意值，`run` 中的通配符不经 `eval` 展开，只有成功的运行才作为基线。打包的桌面应用去除了符号表；`LICENSE` 恢复为 Apache-2.0 原文。

## [32.0.0] - 2026-11-25

sonde moves to Native Shell 0.7.0: closing its window quits it on every platform, asking first only while something
is at work. A finding keeps its name across days, listings and uploads are read as they are, and the app names what
is at work alike everywhere.

### Changed

- Closing sonde's window quits it on every platform, Settings and run windows with it. While a program, a recording
  or a job is at work it asks first, and only once; the Dock and a second launch bring the window back.
- What is at work has one name everywhere: the demo is "Demo", a refused start says "<name> is at work: stop it
  first", quitting during a trial says it keeps nothing, and Windows says Exit. "Expected" is "Copy as expected".
- One primary button while something is at work: Run again is outlined during a trial, and Record…'s Start is
  outlined beside Run.
- The tour's job runs at the pace of its answers, so the time its fix saves matches the prediction.
- Native Shell 0.7.0: title bars, measured and growing table columns, busy buttons; Enter opens a table's focused
  row.

### Removed

- Edit and Full Screen from the Windows and Linux ⋯/☰ menu.

### Fixed

- A finding is told apart only from the run's other findings of its kind: yesterday's `_SUCCESS`, the next Iceberg
  metadata or the previous job's state no longer give it a date or id, and a daily `check` no longer fails on it. It
  is much faster at a million requests. A finding whose sibling is gone keeps its name, and is listed and kept once.
- A paginated listing is no longer "requests one after another"; an upload's parts sent one at a time now are; a
  move's delete waits for its copy. Listings and parts get listing and upload-part code.
- A workload that truly shrank is said, not counted as a saving.
- `python.exe`, `npx.cmd` and the `py` launcher are named by the script they run. `check -f json` gives a gone
  finding its text; `run --help` no longer names `--again`.
- On Windows and Linux the menus' shortcuts (Ctrl+K, Ctrl+N, Ctrl+B…) reach the window.
- The run's time sentence never parts a figure from its unit; long operation names are no longer cut on Linux beside
  Notes; the output's times fit in every language.
- The demo no longer takes you back to its run when it ends if you went elsewhere. "Since the run before" reads as
  words ("1 finding smaller", "2 new"). The palette's recent runs are told apart as the sidebar's are, and the
  sidebar no longer starts an argument with "…".

### 中文

sonde 升级到 Native Shell 0.7.0：关闭窗口即在所有平台退出，只有任务进行时才先询问。发现的名称跨天保持不变，列举与上传按其实际方式解读，应用中对进行中任务的称呼处处一致。

- 变更：关闭 sonde 窗口即在所有平台退出，设置与运行窗口一并关闭；有程序、录制或任务在进行时先询问，且只问一次；程序坞和再次启动会把窗口带回。
- 变更：进行中的任务处处同名：演示称"演示"；被拒的启动说"<名称> 正在进行：先停止它"；试运行中退出会说明不保留任何内容；Windows 上称"退出"。"预期"改为"复制为预期"。
- 变更：有任务进行时只有一个主按钮：试运行期间"再次运行"为描边样式，"录制…"的开始与"运行"不再同为主按钮。
- 变更：导览作业按应答节奏运行，修复节省的时间与预测一致。
- 变更：升级到 Native Shell 0.7.0：标题栏、按实测并可伸展的表格列、忙碌按钮；回车打开表格中的焦点行。
- 移除：Windows 与 Linux 的 ⋯/☰ 菜单去掉"编辑"和"全屏"。
- 修复：发现只与本次运行中同类的其他发现相区分，昨天的 `_SUCCESS`、Iceberg 的下一个元数据或上一个作业的状态不再让它带上日期或 id，每日 `check` 不再因此失败；百万请求时也快得多；兄弟发现消失后，发现保留原名，只列出、只保存一次。
- 修复：分页列举不再算作"逐个请求"；逐个发送的分片上传会被发现；移动时删除会等待复制；列举和分片给出对应代码。工作量确实变小时会说明，不再计为节省。
- 修复：`python.exe`、`npx.cmd` 和 `py` 启动器按其运行的脚本命名；`check -f json` 为已消失的发现给出文字；`run --help` 不再提到 `--again`。
- 修复：Windows 与 Linux 上菜单快捷键（Ctrl+K、Ctrl+N、Ctrl+B…）恢复可用。
- 修复：耗时句不再把数字与单位拆开；Linux 上显示备注时长操作名不再被截断；输出的时间在各语言下完整显示。
- 修复：演示结束时，若你已离开它的运行，不再把你带回；"与上一次运行相比"改为完整的话（"1 项发现变小"、"2 项新出现"）；命令面板的最近运行与侧栏一样能区分彼此，侧栏的参数不再以"…"开头。

## [31.0.0] - 2026-11-23

sonde counts the fixes it recommends, finds requests one after another behind a listing, keeps one identity per finding, knows when anything is at work, and looks at home on macOS, Windows and Linux.

### Changed

- Linux takes macOS's layout: the sidebar is the window's height with its toggle on top, and the menu sits behind ☰.
  macOS: the sidebar toggle sits beside the window buttons, and shortcuts are in the system font. Windows: dialogs
  put the commit before Cancel, the CA example is a Windows path, and no Mica is requested. The sidebar toggle never
  looks pressed.
- Run and Run again use the default policy, narrowed by the project's `[record] policy`; trials and Record… keep
  their own choice.

### Removed

- The command bar's policy choice; the system-wide ⌘⌥R / Ctrl+Alt+R shortcut (and the command history only it read:
  `run.shortcutNothing`, `run.shortcutStarted`); "Start the demo" and the place rows that repeat a tab row in the
  palette (the demo is listed among endpoints); the separate days of an abort rule (`mpu.days`: it uses Abort's age);
  Record…'s own live card and Stop (`timeline.stop`: it is a run like any other).

### Fixed

- Small reads packed into shards, and a crawl read as one listing, are counted fixes with their saving, not "the
  workload shrank".
- Requests that need an earlier one (uploads after a listing, reads of what was just written) wait only for it:
  "one after another" is found and saves its time.
- A finding keeps one identity when a sibling key drops under its threshold: `show --since` no longer lists it
  twice, and `check` no longer flakes.
- "And send the other N requests at once", and `atOnce.requests`, count only what the change leaves; a saving under
  half a percent reads `<1%`; `check -f json` rounds its figures as `show` does.
- A trial, the demo and Record… count as at work like a program: the toolbar, the Dock, and Stop in the palette and
  tray follow them, and nothing starts beside them, not even between a trial's scenarios. Record… opens as the
  newest run, live, and stays open once stopped; the demo and "Apply and run again" open their run as it starts.
- Quitting or closing the window while something is at work asks first. A run that ends shows a toast unless it is
  the run on screen; "Check for updates" opens the tab that has it; the palette opens empty; a replay's dialog
  cannot be closed while it runs.
- Dark mode: run and setting titles are no longer near-black. A figure and its unit never part at a line's end. The
  sidebar shows seconds only when the same command ran twice in one minute. Tables measure their columns ("When"
  and sizes are no longer cut on Linux); macOS's Output times are no longer cut; Chinese "·" leaves no wide gaps on
  Linux; History's figures line up across a row and its axis tells runs in one minute apart.

### 中文

sonde 现在认可它自己推荐的修复，能识别列举之后的串行请求，每条发现只有一个标识，知道何时有任务在进行，并在 macOS、Windows、Linux 上更像本地应用。

- 变更：Linux 采用 macOS 的布局（侧栏占满窗口高度、菜单收在 ☰ 后）；macOS 侧栏切换按钮在窗口按钮旁、快捷键用系统字体；Windows 对话框提交在"取消"之前、不再请求 Mica；侧栏切换按钮不再显示为按下。
- 变更："运行"与"再次运行"使用默认策略，由项目的 `[record] policy` 收紧；试运行和"录制…"保留各自的选择。
- 移除：命令栏中的策略选项；全局快捷键 ⌘⌥R / Ctrl+Alt+R；命令面板中的"启动演示"和重复的位置行；中止规则单独的天数；"录制…"自己的实时卡片和停止按钮。
- 修复：小对象打包成分片、逐个前缀列举改为一次列举，算作修复并计入节省；依赖前一个请求的请求只等待它，"逐个请求"能被发现；同类键降到阈值以下时发现的标识不再变化；"其余 N 个请求同时发"只计入改动留下的请求；不足 0.5% 显示 `<1%`；`check -f json` 取整。
- 修复：试运行、演示和"录制…"与程序一样算作进行中，期间不会启动其他程序（试运行的场景之间也不会）；"录制…"作为最新的运行实时打开；演示和"应用并再次运行"开始即打开其运行；有任务进行时退出或关闭窗口会先询问。
- 修复：深色模式下标题不再接近黑色；数字与单位不在行尾分开；侧栏只在同一分钟内重复时显示秒；表格按实测设定列宽；macOS 输出时间不再截断；Linux 中文"·"不再留大空隙；历史卡片数字对齐。

## [30.0.0] - 2026-11-22

sonde's plan is true now: recording no longer slows a program, a change's time saved holds on a busy pool and for requests sent one after another, a fix's saving is said once and honestly, the fix code works, the analysis is faster than before 29.0, and every run shows its time strip again.

### Changed

- A change's time saved is its requests' share of the waiting, each moment's waiting split among the requests in
  flight: on a busy pool, removing a tenth of the requests saves about a tenth of the time, not nothing. A missing key
  polled saves requests and money, not time.
- Requests sent one after another are weighed on all of them, and come first when sending them at once saves the
  most (an ETL's "206 requests at once, ≈5.33 s" ahead of "write fewer objects, 3.55 s"); a key read and written back
  each time round a loop keeps only its own requests in order.
- The plan puts what is wrong first (a lost update, `obs.rmw`, now a warning; a trial that broke), then what saves
  the most time.
- A fix says the requests it saved and the time its plan predicted ("30 fewer requests (predicted 910 ms less)");
  the run's time is said once, on the since line, against its own noise — the largest move between earlier runs with
  the same findings, so an earlier fix is no longer taken for noise. `show --since` has the band too.
- `check --init` never records a lost update or a fault as known (they fail); `check` says when known findings are
  gone so you can tighten `[check.findings]`; throttling counts get a fifth of room; `run-args` is the run's own store.
- `show -f json`: a diagnosis has `atOnce` (`requests`, `concurrency`, `savesMs`); `time` has `injectedMs`;
  `since.findings[]` has `savedRequests` (its `saved` and `withinNoise` went); `since.change` has `objects` and
  `withinNoise`; `check` has `loose`; `check --init -f json` has `notKnown`.
- The app: every run's Operations shows its time strip again, and a program's output is a tab of its own, Output,
  lined up beside the operations (a program started from the app opens there, on its terminal). Run again opens the
  new run, whose "Since the run before" sentence says what was fixed and links to Compare. A run's time account is one
  uncut line (where most of it went, and the demo store's caveat, in its tooltip). The sidebar names Runs once:
  Runs pressed in Runs, ⌘N and File › New run open the command bar, and ⌘K finds a run. History's Under faults is
  one row per scenario, with its own icon. Compare's charts carry the figures before → after.

### Removed

- The app's sidebar heading, "+" and "Search runs" of the run list (⌘K finds runs); History's advice rows under
  faults (the advice is the trial finding's fix); Compare's tiles.
- "No noise band yet", the plan hint without a plan, the kinds table for a run of fewer than 10 requests (`--all`
  shows it), and the `{trial}` warning for programs that write nothing.

### Fixed

- Requests through sonde no longer wait an extra ~40 ms when the answer comes in a few pieces (8–64 KiB): the
  program-facing sockets send at once (TCP_NODELAY). The wait made a run slower than the program alone and was counted
  as "your program's own"; a program of 91 requests went from 4.4 s to 3.0 s through sonde.
- The analysis is faster than 29.0's and 28.0's: a million requests' plan takes about half the time (the waiting is
  reckoned once per run, not once per finding).
- A finding has one identity in the plan, the fix loop and `check`: a run again no longer says "open" and "new" for
  the same finding, and `check` no longer flakes on it.
- The same files read or written in fewer requests are no longer "the workload shrank"; a finding now only under its
  threshold reads as it was; a fixed finding is no longer credited with the whole run's change.
- Findings were joined into one diagnosis through a third finding they did not share objects with.
- The time account no longer calls a `run --listen` run's or a log import's idle time "your program's own", and says
  a trial's injected delays apart.
- `verify` replays the run as it was given (`--url`, `-e`, `-o`), and a run finds its program's earlier runs with or
  without `-o`.
- The fix code sonde prints does what it says: boto3 reads the rest of a body cut short, times out well under a
  stall, raises on keys DeleteObjects did not delete and backs a poll off (fewer requests, not less time); JS times
  out with `socketTimeout`; Go reads the rest of a cut body, times out on the response header and checks DeleteObjects'
  errors (two of its fixes did not compile); Java times out each read and its "eight at once" compiles.
- With `sonde run --demo`, an aws-chunked upload with a checksum (the AWS SDK for Java's default) stored its framing
  in the object, 72 bytes too long; real stores were never affected.
- The app: Run while a program runs says why it cannot, with Stop; History's trend sentences are no longer cut.
- `url` 2.5.9 (RUSTSEC-2026-0592: a nested `blob:` URL could overflow the stack in `Url::origin()`).

### 中文

sonde 的计划现在可信了：录制不再拖慢程序；连接池满载和请求依次发出时，省下的时间都算得对；修复的节省只说一次且如实；修复代码能用；分析比 29.0 之前还快；每次运行都重新显示时间条。

- 变更：一项改动省下的时间按其请求在等待中所占的份额计算（每一刻的等待由同时在途的请求均分）：连接池满载时去掉十分之一的请求约省十分之一的时间，而不是零；轮询缺失的键只省请求和费用，不省时间。
- 变更：依次发出的请求按全部请求衡量，并发能省最多时间时排在第一；循环里每次读写回的键只让自己的请求保持顺序。
- 变更：计划把出错的问题放在最前（丢失的更新 `obs.rmw` 现为警告、试验中崩溃），再按节省的时间排序。
- 变更：修复只说它少了的请求和计划预计的时间；整次运行的时间只在 since 一行说一次，并与该程序发现相同的以往运行的波动比较，之前的修复不再被当作波动；`show --since` 也给出波动范围。
- 变更：`check --init` 不再把丢失更新和故障记为已知；已知发现消失时 `check` 提示收紧；限流计数有五分之一余量；`run-args` 写运行自己的存储。
- 变更：`show -f json` 诊断新增 `atOnce`，`time` 新增 `injectedMs`；`since.findings[]` 新增 `savedRequests`（去掉 `saved`、`withinNoise`）；`since.change` 新增 `objects`、`withinNoise`；`check` 新增 `loose`；`check --init -f json` 新增 `notKnown`。
- 变更：应用中每次运行的"操作"页重新显示时间条，程序输出回到独立的"输出"标签页；"再次运行"打开新的运行；耗时说明只占一行不截断；侧边栏只出现一次"运行记录"，⌘N 和"文件 › 新建运行"打开命令栏，⌘K 查找运行；"历史"中故障场景每个一行；"对比"图表说明给出前 → 后的数字。
- 移除：侧边栏运行列表的标题、"+"和"搜索运行"；"历史"故障下的建议行；"对比"的数字卡片；"还没有波动范围"、没有计划时的计划提示、少于 10 个请求时的类型表、不写入的程序的 `{trial}` 警告。
- 修复：经 sonde 的请求在应答分几块到达（8–64 KiB）时不再多等约 40 ms（程序一侧也启用 TCP_NODELAY）；这段等待曾被算作"程序自身"的时间，一个 91 个请求的程序经 sonde 从 4.4 秒降到 3.0 秒。
- 修复：分析比 29.0 和 28.0 都快，一百万请求的计划约省一半时间。
- 修复：同一发现在计划、修复循环和 `check` 中只有一个标识；用更少请求读写同样的文件不再算"工作量变小"；修好的发现不再记上整次运行的变化；发现不再经由第三个发现被合并；时间账不再把 `run --listen` 和日志导入的空闲时间算作程序自身，并单独说明试验注入的延迟。
- 修复：`verify` 按原样重放 `--url`、`-e`、`-o`；有无 `-o` 都能找到程序之前的运行。
- 修复：sonde 给出的修复代码名副其实（boto3、JS、Go、Java，含两段编译不过的 Go 代码）。
- 修复：`--demo` 下 aws-chunked 带校验和的上传把分块格式存进了对象；真实存储从未受影响。
- 修复：程序运行时点"运行"会说明原因并提供"停止"；历史趋势说明不再被截断。
- 依赖：`url` 2.5.9（RUSTSEC-2026-0592）。

## [29.0.0] - 2026-11-22

sonde answers with one plan: where the run's time went, then what to change, each change with the time it saves; a run again says only what changed, and sonde is smaller — fewer commands, one place for runs, no terminal UI.

### Changed

- Findings are one plan of diagnoses, ranked by the run's time saved ("≈1.9 s of 6.1 s (31%)", money beside it from
  a cent): findings with one root cause (the same objects) are one diagnosis with one saving and one fix, and
  requests one after another join the diagnosis that owns them ("and send the other 62 requests 8 at once"),
  counting only what no other fix removes and what can go at once, its fix for the real operation. Small-object fixes
  pick JSONL, Parquet or tar by what the objects hold.
- A reading opens with where the time went: the program's own, the S3 round trips (count and median), the bytes
  when moving them took most; when most of it is the program's own, it says so. The demo store's times are marked
  indicative.
- What a fix saved is the run's time and money against the prediction ("1.2 s less (predicted 1.5 s)"), or "within
  noise" when the run moved less than the program's own earlier runs of the command vary. Findings are judged by
  their counts alone: `back` is gone (new or more).
- A fault scenario not survived is a finding (`trial`) with its line of code and the fix for the SDK, read fixed or
  open by the next trial; `run --again` is removed (a trial runs every scenario).
- `check --init` records the run's open findings by count (`[check.findings]`), writes the program's own command
  (`--demo` for a demo run) and honours `-f json`; `check` fails on a new finding or one that grew.
- A program run again says what changed since its run before: fixed with what it saved, each diagnosis still open on
  a line with its code line, new ones in full; `sonde show` has the whole plan. `run --trial` prints the clean run's
  head line, one verdict per scenario and what did not survive.
- `show -f json` is lean: each diagnosis carries its text, code lines (`at`), fix and saving, so `diagnoses[0]` is
  the next step; `findings` only with `--all`; no `phrases`, `impact`, `level` or `summary.kinds`; `since` is null on
  a first run and says each finding's change once (`since.findings`, its `measured` now `saved`); figures rounded.
- `show RUN --since OTHER` compares two runs (it replaces `compare`); `sonde replay RUN -e E` replays one;
  `sonde run --listen [ADDR]` serves an endpoint with no program (it replaces `proxy`); `sonde endpoints test E
  --probes BUCKET` runs the probes (it replaces `probe`). `endpoints add ID --profile P` with no URL takes the
  profile's endpoint and region; `check -f markdown` reads the report's link from `SONDE_REPORT_URL`.
- The app: Runs is where a program is run — with no run chosen it is the command bar, and a running program is the
  newest run, its terminal beside its operations; the places are Runs, Buckets and Settings, and Activity opens from
  the View menu, ⌘⇧A or the palette. A run's header is its command, where its time went and one line of figures;
  output stands beside the operations; Group by is on the operations' title; a chart's title says how to read it;
  endpoints are tested from their ⋯.
- The app: a run's findings are its plan, a diagnosis a line with the time it saves; choosing one narrows the
  operations and opens its fix in the inspector — the line of code, the change for the program's own SDK (others in a
  menu), Apply — and "Run again" steps back to outline. A trial's verdicts fill the run's History as they come, and
  what broke is among the run's diagnoses; "Run trials again" asks the plan anew.
### Removed

- The terminal UI (`sonde tui`) and its release build.
- `sonde compare` and `compare ORIGINAL REPLAY`, `sonde proxy`, `sonde probe` with `probe list/runs/diff` and saved
  probe runs, and exit code 3 (probes that could not run exit 70).
- `--rate`, `--concurrency`, `run --live`, `endpoints import`, `check --report-url`, `bucket size --cached` and
  `--no-multipart`, `show --by sdk|status`; config `concurrency`, `rate-limit`, `exports-dir`, `downloads-dir` and
  `[settings.prices.by-class]` (old files still load; the keys are ignored).
- Schemas `compare`, `compare-answers`, `probe-list`, `probe-runs`, `probe-diff` (`compare-replay` is `replay`,
  `probe` is `endpoints-probes`).
- The app's Run place, Output tab, the run header's tiles and the chart cards' ⓘ.
- The app's trial results dialog and "Try again what broke"; a finding's inline advice and SDK tabs.
### Fixed

- A finding under its threshold in a large run and over it in a small one read "back" with the same count.
- A trial's clean run of another command was compared with the program's runs and became the run the next one was
  compared with.
- `show --by key` puts a listing under its prefix, not its bucket; "1 object"; no lines for amounts under a cent.

### 中文

sonde 现在给出一份改动计划：先说运行的时间花在哪里，再说改哪里、各省多少时间；再次运行只说变化；sonde 也更小了——命令更少、运行只有一个位置、去掉终端界面。

- 变更：发现合并为一份按节省的运行时间排序的诊断计划（"≈1.9 s / 6.1 s（31%）"，满一分钱才附金额）；同一根因（同一批对象）
  的发现合为一条诊断，只给一个节省值和一个修复；串行请求并入所属诊断，只计其他修复不会去掉、且能同时发出的请求，
  修复按实际操作给出；小对象修复按内容选 JSONL、Parquet 或 tar。
- 变更：读数先说明时间花在哪里（程序自身、S3 往返、传输）；大部分时间在程序自身时会直说；演示存储的耗时标为仅供参考。
- 变更：修复节省改为整次运行的耗时和费用（"少了 1.2 s（预计 1.5 s）"），变化小于该程序以往同一命令运行的波动时显示"在波动范围内"；
  发现只按计数判断，去掉"又出现"。
- 变更：未扛住的故障场景成为一条 `trial` 发现，带代码行和 SDK 修复，下次试验判定已修复或未修复；移除 `run --again`。
- 变更：`check --init` 记录当前未修复的发现及计数（`[check.findings]`）、写入程序自己的命令并支持 `-f json`；`check` 遇到新发现或计数增长即失败。
- 变更：再次运行只说变化（已修复及节省、未修复的每条一行、新出现的完整列出），完整计划见 `sonde show`；`run --trial` 只打印首行、每个场景一行结论和未通过项。
- 变更（不兼容）：`show -f json` 精简，每条诊断直接带文字、代码行（`at`）、修复和节省；`findings` 仅在 `--all` 下输出；
  去掉 phrases、`impact`、`level`、`summary.kinds`；首次运行 `since` 为 null；`measured` 改名 `saved`；数值取整。
- 变更：`show RUN --since OTHER` 取代 `compare`；`sonde replay RUN -e E` 重放；`sonde run --listen` 取代 `proxy`；
  `sonde endpoints test E --probes BUCKET` 取代 `probe`；`endpoints add --profile` 不带 URL 时取 profile 的端点与区域。
- 变更：应用中"运行记录"即运行程序之处，未选中运行时是命令栏，运行中的程序是最新一条运行；位置只有运行记录、桶和设置，
  "活动"从"显示"菜单、⌘⇧A 或命令面板打开；运行标题为命令、时间去向和一行数字；输出在操作旁；图表标题说明如何阅读。
- 变更：应用中运行的发现即计划，每个诊断一行并附可节省的时间；选中后筛选操作，并在检查器中打开修复（代码行、程序自身 SDK 的改法，
  其他 SDK 在菜单里、应用），"再次运行"改为次要按钮；试验结论实时填入运行的"历史"，失败项出现在诊断中；"再次试验"重新显示计划。
- 移除：终端界面（`sonde tui`）；`compare`、`proxy`、`probe` 及其子命令和保存的探测记录、退出码 3；`--rate`、`--concurrency`、
  `run --live`、`endpoints import`、`check --report-url`、`bucket size --cached/--no-multipart`、`show --by sdk|status` 及相关配置项；
  应用的"运行"位置、"输出"标签页、标题指标卡和图表上的 ⓘ。
- 修复：大运行中低于阈值、小运行中超过阈值的发现被显示为"又出现"；命令不同的试验干净运行被当作程序的上一次运行；
  `show --by key` 把列举归到前缀下；"1 object" 单数；不足一分钱的金额不再单列。

## [28.0.0] - 2026-11-21

sonde's JSON always parses, its savings and imports count what really happened, a pasted command runs only what it says, and the app no longer stops while it opens a large run.

### Changed

- `show`, `check`, `compare` and `share` with no run named refuse (64) when this folder has none, instead of taking
  another program's newest run.
- `check --set-baseline` accepts a run written with `-o`; `--baseline none` means no baseline, sonde.toml's included.
  In the GitHub Action, `baseline: auto` that finds nothing leaves sonde.toml's baseline in place.
- `endpoints add` and `--url` take the region from an AWS URL, else `AWS_REGION`, before us-east-1.
- `import` prints its summary on stderr, as `run` does: stdout is only what was asked for.
- The app's settings apply silently, without a "Settings saved · Undo" toast after each change (`settings.saved`,
  `common.undo`).
- The app: Versions of an object is on ⇧⌘H (Ctrl+Y is Redo on Windows and Linux), and Buckets' sections (⌥⌘1–4) no
  longer fire while typing. File › Run is gone (⌘1 opens Run); the Window menu is macOS's alone; macOS's app menu says
  "Settings…", Linux's "Quit".
### Fixed

- `-f json` is always valid JSON: a key's DEL, C1 controls or direction marks are written `\u007f`, `‮`, never
  as the terminal escapes them.
- `check --baseline` naming a missing file or an `http://` URL is a usage error (64) that says what to do;
  `--tolerance` and `[check] tolerance` refuse a negative value or a non-number.
- What a fix saved is measured right when keys hold a run's own id (`jobs/{id}/state.json`): a drop from 40 reads to
  36 saves 4, not 39.
- A smaller workload is no longer read as a fix: with the same command, a run a third or more below what fixing the
  earlier run's findings would leave says "the workload shrank" and counts no saving.
- A listing retried after errors counts once in `obs.listed`, and a small upload whose part was retried is still a
  small upload. A trial's outcome is never lowered by a later reason: broke stays broke.
- Imports: a HAR's status 0 and an access log's `-` are no answer, not priced; CloudTrail's `NoSuch*` and `*NotFound`
  errors are 404, conflicts 409; buckets are read from R2, GCS and Spaces hosts and from names that hold `.s3`; a HAR
  entry with no time is skipped and counted instead of failing the import; a base64 error body is read.
- "Copy as curl" and "copy as aws cli" quote every value taken from a record, so a crafted method, region or
  operation name in a shared run cannot run commands where it is pasted; a store's region is taken only as letters,
  digits and dashes.
- A request signed with a non-ASCII UTF-8 header (`x-amz-meta-name: café`, as the Go SDK and minio-go send) is no
  longer refused; a value that is not UTF-8 is refused with the reason.
- An upload sent as unsigned aws-chunked counts its payload, not its framing. A virtual-hosted bucket in capitals or
  with a final dot (`b.LOCALHOST.`) is read as that bucket.
- Under `no-delete`, a rename can no longer pass as a PutObject through the SDKs' `x-id` marker.
- A store's error body that stops part way is a transport error, not forwarded with a wrong length; only its first
  64 KiB is held. The proxy raises its open-files limit and no longer spins when out of them. A transport error
  naming a presigned URL is redacted; two sondes renewing the certificate no longer remove each other's lock.
- Replay sends DeleteObjects and settings documents with the Content-MD5 of what it sends, keeps a `?` in a copy
  source's key, and leaves out pages that go on from the original store's version or upload markers.
- A layout whose listing stopped at its cap says so and no longer calls the files past it missing; a GET that fails
  no longer ends a SlateDB, lakeFS or Woodpecker analysis; a local folder gives nothing outside it.
- A listing ends with an error when a store hands back a page marker again, instead of running forever; probe
  cleanup aborts uploads on every page and removes a temporary bucket whose creation went unanswered.
- `consistency.list-after-write` no longer fails a store that kept a write the client saw fail.
- `run --demo -o x.sonde` no longer overwrites `x-fixed.sonde` without `--force`; `runs prune` keeps a run still being
  recorded.
- The app no longer stops while it opens, receives or is handed a large run (a drop, a double-click, `sonde://open`):
  the run is read off the window's thread, and a live run no longer reads the whole runs folder every second.
- Stop pressed just after Run stops the program as soon as it starts; "Stopped" is said only when it did.
- Counts, sizes, durations and costs use the region's separators alike, and one minus sign.
- Time no longer shows the previous stretch's figures under a new one; Load all waits for a page being loaded
  instead of doing nothing; a search or size scan replaced as it starts no longer runs on.
- Compare… names runs of other days by their date; an operation of more than about 100,000 requests opens.
### 中文

sonde 的 JSON 总能解析，修复节省和导入按真实发生的计算，粘贴的命令只执行它写的内容，应用打开大运行时不再卡住。

- 变更：未指定运行且本目录没有运行时，`show`、`check`、`compare`、`share` 直接拒绝（64），不再取别的程序的运行。
- 变更：`check --set-baseline` 接受用 `-o` 写出的运行；`--baseline none` 表示不用基线（包括 sonde.toml 里的）；
  Action 的 `baseline: auto` 找不到时保留 sonde.toml 的基线。
- 变更：`endpoints add` 与 `--url` 先从 AWS 地址、再从 `AWS_REGION` 取区域，最后才用 us-east-1。
- 变更：`import` 的摘要与 `run` 一样输出到 stderr。
- 变更：应用的设置改后静默生效，不再弹出“设置已保存 · 撤销”。
- 变更：对象的版本改为 ⇧⌘H（Ctrl+Y 在 Windows 和 Linux 上是重做）；输入时不再触发桶的分区快捷键（⌥⌘1–4）；
  移除“文件 › 运行”（⌘1 打开运行）；“窗口”菜单仅 macOS 有；macOS 应用菜单为“设置…”，Linux 为“Quit”。
- 修复：`-f json` 始终是合法 JSON：键里的 DEL、C1 和方向控制符写作 `\u007f`、`‮`。
- 修复：`check --baseline` 指向不存在的文件或 `http://` 地址时为用法错误（64）并说明下一步；`--tolerance` 拒绝负数和非数。
- 修复：键里带运行自己的 id 时，修复省下的量算对了（40→36 省 4，而不是 39）；工作量变小不再被当成修复。
- 修复：出错后重试的列举只算一次；分片被重试过的小上传仍算小上传；试验结果不会被后面的原因降级。
- 修复：导入：HAR 状态 0 和访问日志的 `-` 视为没有响应、不计费；CloudTrail 的 NoSuch*/NotFound 为 404、冲突为 409；
  能从 R2、GCS、Spaces 主机和含 `.s3` 的桶名读出桶；缺时间的 HAR 条目跳过并计数；base64 错误体可读。
- 修复："复制为 curl / aws cli"对取自记录的每个值加引号，分享的运行不能借此在粘贴处执行命令。
- 修复：带非 ASCII UTF-8 签名头的请求不再被拒；未签名 aws-chunked 上传按负载计字节；大写或末尾带点的虚拟主机桶名能被识别；
  no-delete 下重命名不能借 `x-id` 冒充 PutObject。
- 修复：中途中断的存储错误体记为传输错误；代理提高文件句柄上限且耗尽时不再空转；含预签名 URL 的传输错误被脱敏；
  两个 sonde 同时续期证书不再删掉对方的锁。
- 修复：回放附上 Content-MD5、保留复制源键里的 `?`、略过沿用原存储标记的翻页；布局列举截断时会说明且不再误报缺失；
  一次 GET 失败不再中止 SlateDB、lakeFS、Woodpecker 分析；本地目录不会读出其外的文件。
- 修复：存储重复返回翻页标记时列举报错结束；探测清理处理每一页上传和未应答的临时桶；
  `consistency.list-after-write` 不再误判。
- 修复：`run --demo -o x.sonde` 不再未经 `--force` 覆盖 `x-fixed.sonde`；`runs prune` 保留正在录制的运行。
- 修复：打开、拖入、双击或经 `sonde://open` 打开大运行时，应用不再卡住；录制中不再每秒读取整个运行目录。
- 修复：点击运行后立即停止，程序一启动就会停止；只有真正停止时才显示“已停止”。
- 修复：计数、大小、时长和费用统一使用地区的分隔符和同一个负号。
- 修复：时间页不再在新时段下显示上一时段的数字；“全部加载”会等正在加载的一页；被取代的搜索或容量扫描不再继续运行。
- 修复：“比较…”中不同日期的运行显示日期；超过约十万个请求的操作能打开。

## [27.0.0] - 2026-11-20

sonde's findings and costs now follow the order requests were sent, nothing secret leaves in a share, and the Time pane opens at once.

### Changed

- Time: the pane opens at once. Its charts are built as they come into view, not all before the pane shows; every
  chart is still there.
- The app is built on Native Shell 0.6.1 (fixes from its 0.6 line).
- The GitHub Action's `run-args` and `check-args` are words as written: a `$VAR` in them is no longer expanded (use
  `${{ vars.X }}` or `${{ env.X }}`).

### Fixed

- A run is read in the order its requests were sent. The recorder writes each request when its answer is in, so a
  run file is in the order they finished; read so, a range read again after a write looked unchanged
  (`obs.rangeagain`), a HEAD was paired with a GET sent before it (`obs.headget`), a write sent before a read was a
  read-modify-write (`obs.rmw`), and what a run leaves stored counted a delete before the write it followed.
- A DeleteObjects body is read by one XML reader everywhere: `a&amp;b` is the key `a&b`, and a prefixed `<s3:Key>`
  is a key. Before, each place had its own text search.
- What a run leaves stored counts the keys a DeleteObjects deletes (on a versioned bucket, a marker each, or the
  version named), and a RenameObject's object under its new name; a replay seeds a rename's source and sends it.
- `obs.markers` saves a DeleteObjects only when it deletes directory markers alone, and `obs.wholeread` sets a whole
  read against ranges of the same object, nothing written to it between.
- An AWS CLI run is offered no boto3 code as a fix.
- Redaction masks S3's `<CanonicalRequest>` and `<CanonicalRequestBytes>` (SignatureDoesNotMatch echoes every signed
  header's value there: a session token, an SSE-C key), finds presign parameters in any text, in any case and after
  any separator (`&amp;`, a canonical query line), and masks an element an error body was cut inside to its end.
- `sonde share` hides the word after an option that names a secret (`--token …`) and a URL's password
  (`https://me:…@host`) in the command, and escapes every `<` in the run it carries, so no text in it opens a
  comment or closes the page's script.
- `no-delete` reads a PutBucketVersioning document as XML: anything but plain `Enabled` is refused (before,
  `Suspen&#100;ed`, a comment or a UTF-16 body went through).
- An injected fault's error document escapes its code and message; a fault's code is letters and digits.
- The GitHub Action no longer `eval`s `run-args`, `check-args` or a plain `run`: they are split into words, quotes
  kept, and nothing in them is run or expanded.
- `--tls`: two sondes renewing the certificate at once no longer mix their files (`tls/make.lock`), and
  `bundle.pem` is rewritten only when it changes.
- `sonde run` names the line that sent a request again with the AWS SDK for JavaScript v3's newer releases (the
  client moved to `@smithy/core`), and in a program written as ES modules (`import`), on any Node.js the SDK runs on.
- The README named the GitHub Action `@v25`; it names the current major, and a check keeps it in step.

### 中文

sonde 的发现和费用现在按请求的发出顺序计算，分享不再带出任何密钥，时间页立即打开。

- 时间页立即打开：图表在滚动到可见时才构建，不再在页面显示前一次性全部构建；所有图表仍然都在。
- 应用基于 Native Shell 0.6.1（包含其 0.6 系列的修复）。
- GitHub Action 的 `run-args` 和 `check-args` 按原文分词，其中的 `$VAR` 不再展开（请改用 `${{ vars.X }}` 或 `${{ env.X }}`）。
- 修复：运行按请求的发出顺序读取。录制器在应答到达时才写入请求，运行文件因此按完成顺序排列；以前按此顺序分析时，
  写入之后再次读取同一范围被当作内容未变（`obs.rangeagain`），HEAD 会与在它之前发出的 GET 配对（`obs.headget`），
  先发出的写入被当作“读后写”（`obs.rmw`），存储留存也会把删除算在它之后才发出的写入之前。
- 修复：所有地方都用同一个 XML 解析器读取 DeleteObjects 请求体：`a&amp;b` 就是键 `a&b`，带前缀的 `<s3:Key>`
  也算键。以前各处各自按文本查找。
- 修复：运行留存的存储会计入 DeleteObjects 删除的键（开启版本控制的桶上，每个键留下删除标记，或删除指定的版本），
  RenameObject 的对象按新名称计；回放会为重命名的源对象预置数据，并发送重命名的源。
- 修复：`obs.markers` 只在 DeleteObjects 全部删除目录标记时才计为可省；`obs.wholeread` 只把整读与同一对象、
  中间没有写入的范围读取相比。
- 修复：AWS CLI 的运行不再给出 boto3 代码作为修复。
- 修复：脱敏现在会遮盖 S3 返回的 `<CanonicalRequest>` 和 `<CanonicalRequestBytes>`（SignatureDoesNotMatch 会在其中回显
  所有签名头的值，包括会话令牌和 SSE-C 密钥），能在任意文本中识别预签名参数（不区分大小写，`&amp;` 或规范查询行也可），
  错误正文在某个元素中间被截断时，该元素一直遮盖到末尾。
- 修复：`sonde share` 会隐藏命令中密钥类选项后面的那个词（`--token …`）和 URL 中的密码（`https://me:…@host`），
  并转义所携带运行数据中的每个 `<`，任何文本都无法开启注释或提前结束页面脚本。
- 修复：`no-delete` 现在按 XML 解析 PutBucketVersioning 请求体，只放行明确的 `Enabled`，其余一律拒绝（以前
  `Suspen&#100;ed`、注释或 UTF-16 编码的请求体可以通过）。
- 修复：注入故障的错误文档会转义错误码和消息；故障的错误码只能由字母和数字组成。
- 修复：GitHub Action 不再对 `run-args`、`check-args` 和普通的 `run` 使用 `eval`，而是按词拆分并保留引号，其中的内容
  不会被执行或展开。
- 修复：`--tls`：两个 sonde 同时续期证书时不会再混用彼此的文件（`tls/make.lock`），`bundle.pem` 仅在内容变化时重写。
- 修复：AWS SDK for JavaScript v3 的较新版本（客户端移到了 `@smithy/core`）下，`sonde run` 重新能指出发出请求的代码行；
  以 ES 模块（`import`）编写的程序同样可以，适用于该 SDK 支持的任何 Node.js 版本。
- 修复：README 中 GitHub Action 写的是 `@v25`，现改为当前主版本，并新增检查保证主版本号一致。

## [26.0.0] - 2026-11-19

sonde now records what the program really got, guards deletes more strictly, and looks at home on each system.

### Changed

- **The app, refined on each system:**
  - macOS: the sidebar runs the window's height with the window's buttons in it, and the toolbar stands over the
    place only. Settings' tabs are centred. The palette's scrim is lighter in light mode.
  - Windows and Linux: shortcuts are written in the interface's face (Ctrl+K), not in monospace.
  - Time: the charts are no longer boxed. Each group (Traffic, Latency, Errors, Where) is a section with its name.
  - A run's row in the sidebar says its count first ("18 requests · curl · demo"), so what sent it and where give
    way first, with no gap.
  - Buckets › Objects: "Flat listing" moved into the bucket's ⋯ (still ⇧⌘F), so the row over the objects keeps to
    one line beside the inspector.
  - The endpoint form puts the CA file and the buckets side by side: its Save stays in view in a short window.
  - A fix's code sits closer in its well. A disabled field's text is easier to read in dark mode.

### Fixed

- A request the program stops waiting for (its timeout, a closed connection) while the store is still answering
  is recorded, with the transport error "the program stopped waiting for the store's answer". Before, it was lost.
- A download the program stops reading part way is recorded with the bytes it read (its transfer and egress too),
  not with the whole object's length. Stopping early is no error: a reader may want only a file's header.
- A request sonde sends itself (a probe, a listing, a download, a replay) is timed from when it went, as
  the proxy's are, not from when its answer was read: a slow answer no longer moved it later on the timeline.
- A run file whose disk filled for a moment mid-line stops there: only its last line is torn, and the records before
  it are read. Before, the next record was written after the half line and the file read as broken.
- `no-delete` reads a DeleteObjects body as XML: a batch with an object the old reader missed (`<Object >`, a
  second `<Key>`, a prefix, CDATA, a comment) or anything else it does not expect is refused, not forwarded.
- Restoring a key with another delete marker under its latest one says the key stays deleted. Before, the plan
  named an older version as becoming current.
- A lifecycle plan is refused when the bucket's lifecycle changed since it was made. Before, its PUT replaced a
  rule added meanwhile.

### 中文

sonde 现在如实记录程序真正拿到的内容，删除保护更严格，界面在各平台上更像原生应用。

- **各平台的界面更精致：**macOS 上侧边栏占满窗口高度，窗口按钮位于其中，工具栏只在内容区上方；设置的标签居中；
  浅色模式下命令面板的遮罩更淡。Windows 和 Linux 上的快捷键改用界面字体（Ctrl+K）。
- 时间页的图表不再加框，按流量、延迟、错误、位置分节并显示节名。
- 侧边栏的运行记录先写请求数（"18 个请求 · curl · demo"），空间不够时先省略发出者和端点，不再留空隙。
- 桶 › 对象："平铺列出"移到桶的 ⋯ 菜单（仍可用 ⇧⌘F），对象上方的一行在检查器旁不再折行。
- 端点表单把 CA 文件和桶并排放置，窗口较矮时"保存"仍在视野内；修复代码块更紧凑；深色模式下禁用的输入框文字更易读。
- 修复：`no-delete` 现在按 XML 解析 DeleteObjects 请求体，含有旧解析器漏看的对象或结构不符合预期的批量删除一律拒绝，
  不再转发。
- 修复：最新删除标记下面还有删除标记时，恢复计划会说明对象仍处于删除状态，不再声称旧版本会成为当前版本。
- 修复：生命周期计划生成后若存储桶的生命周期配置已被改动，执行时会拒绝并要求重新生成计划，不再覆盖期间新增的规则。
- 修复：程序在存储还未应答时就不再等待（超时或关闭连接）的请求现在也会被记录，并标为传输错误；以前会丢失。
- 修复：程序读到一半就放弃的下载，现在按实际读到的字节数记录（传输量和出网费也按此计算），不再按整个对象的长度；
  提前停止读取不算错误，程序可能只需要文件头。
- 修复：sonde 自己发出的请求（探测、列举、下载、回放）的时间改为发出的时刻，与代理记录一致，不再取读完应答的
  时刻；慢应答不会再让它在时间线上后移。
- 修复：磁盘在写到一行中间时短暂写满，运行文件就停在那里，只有最后一行不完整，之前的记录照常读出；以前下一条记录会
  接在半行之后，整个文件读不出来。

## [25.0.0] - 2026-11-18

sonde now names the setting to change and what it saves, in money too.

### Added

- **Fixes in the engine's own words:**
  - A finding names the engine's setting, its value and where the program sets it: SlateDB
    (`manifest_poll_interval`, `flush_interval`), DuckDB, rclone, s5cmd, Trino and Hadoop s3a. Delta, Lance and
    Iceberg cleanups name the table's real path.
  - `show -f json` gives it as `fixes[].setting` (`engine`, `key`, `value`, `where`), an edit an agent can apply.
  - A program an engine drove gets no SDK code that does not fit it. `object_store` programs get Rust fixes.
  - The app's fix shows the setting first, with Copy and a press that opens the file that sets it.
  - Text, markdown and the TUI say the setting too.
- **Bytes and money, made whole:**
  - A run's cost is split into requests, transfer (egress) and the storage it leaves a month, with noncurrent
    versions in a versioned bucket.
  - Egress is priced per vendor (AWS, GCS, OSS; R2, Wasabi, B2, MinIO and Ceph at 0) and charged when the endpoint
    says `egress = true`. Until then it is said, not counted.
  - `check --max-transfer` (or `[check] max-transfer`) holds the bytes a run may send out.
  - Four findings:
    - `obs.rangeagain`: the same range read again;
    - `obs.wholeread`: large objects read whole and in ranges;
    - `obs.smallreads`: a storm of small reads;
    - `obs.crawl`: many prefixes listed once each.
  - Time: "What did the run cost, and when?", requests, transfer and storage stacked.
- **The first minute:**
  - The welcome's demo runs a small job and opens its run on the finding, with the line of code that sent it. The
    built-in store answers it as a nearby region would (20 ms for a HEAD or a LIST, 40 ms for a GET or a PUT), so
    its run reads the same on every machine.
  - "Apply and run again" applies the fix and says what it saved, measured beside the prediction. It works on every
    system with nothing installed.
  - Run proposes the commands a chosen folder runs: Makefile, package.json, pyproject, Python and Spark programs,
    `go run .`, `cargo run`.
  - rclone (`RCLONE_S3_*`) and the DuckDB CLI (`-init` with `SET s3_*`) go through sonde by themselves.
- **S3 coverage:**
  - RenameObject (refused under `no-delete`, as it removes its source) and UpdateObjectEncryption are named.
  - The checksums SHA512, MD5, XXHASH64, XXHASH3 and XXHASH128 are read, verified and probed.
  - New probes: `cond.delete-if-match` and `cond.copy-dest-if-match`. There are 52 probes in all.
- `sonde completions <shell>` and `sonde man <dir>`. The terminal archives carry both.
- Settings › Updates: **Install when sonde quits**, offered first while a recording or a job runs.
- Release notes in Chinese, when a release writes them.

### Changed

- **Native Shell v0.6.0.** The apps require `>=0.6, <0.7`.
- Motion moves on one spring, and nothing moves under reduced motion.
- An object request sonde cannot name is `Unknown`, not GetObject, PutObject or DeleteObject (by `x-id` when it
  names one).
- An Iceberg manifest nested more than 32 deep is an error, not a crash (apache-avro 0.23).
- **Breaks** in `show -f json` and `check -f json`:
  - `cost` requires `requests`, `transfer` and `storage`; `cost.amount` (and each kind's, prefix's and caller's)
    includes egress when it is charged.
  - `whatIf` and `runPoint` carry `bytesOut`.
  - The verdict gains `transfer`.
  - A trial's `advice` also carries its English (`text`).
  - `fixes[]` puts an engine's setting first and drops SDK code when an engine sent the requests.
- CI checks Rust 1.97 (the declared minimum), runs MinIO, checks DuckDB through sonde, and checks that the README's
  pictures are the approved tour's.

### Fixed

- Share in the app opens the page in the browser. Before, it said so and opened nothing.
- `sonde share` works with Native Shell 0.6's page, whose stylesheet is linked.
- An update of the app around sonde no longer announces the running version as new.

### Removed

- The welcome's "The demo is ready: press Return" (`welcome.demoReady`): the demo runs, and its run opens on its
  finding.

### 中文

sonde 现在会指出该改哪个设置，以及能省多少，包括省多少钱。

- **用引擎自己的设置给出修复：**SlateDB、DuckDB、rclone、s5cmd、Trino、Hadoop s3a 的修复直接写出设置名、取值和程序里
  设置它的位置（`fixes[].setting`），应用里可一键复制；`object_store` 程序也有修复建议。
- **字节和费用算完整：**费用拆成请求费、出网费、每月存储费（含版本桶里的旧版本）；出网费按厂商定价，端点设置
  `egress = true` 后计入；`check --max-transfer` 限制出网流量；新增四类发现：重复读取同一范围、整读大对象、小对象读
  风暴、遍历大量前缀；时间页新增"这次运行花了多少钱、花在什么时候"。
- **首分钟：**欢迎页的演示跑一个小任务并停在发现上（内置存储按就近区域的延迟应答，每台机器上结果相同），
  "应用并重跑"后显示实测节省和预测；运行页根据文件夹推荐命令；rclone 和 DuckDB 自动连到 sonde。
- **S3 覆盖：**识别 RenameObject、UpdateObjectEncryption；支持 SHA512、MD5、XXHash 校验；新增条件删除、复制目标
  条件两项探测，共 52 项。
- 新增 `sonde completions`、`sonde man`；设置 › 更新新增"sonde 退出时安装"；Native Shell 升级到 v0.6.0，动效统一
  为一套弹簧。
- 修复：应用里的"分享"现在会真的打开页面。

## [24.0.2] - 2026-11-16

### Fixed

- **The docs match what sonde does:**
  - A run file is read in sonde's own format version only (contract.md said every older one).
  - `check`'s wording as each format writes it ("past the N it may use" in markdown), its closings, its exit codes
    and `--init` (refused when `sonde.toml` exists; errors as measured; the room is `--tolerance`).
  - The head line of a run, the variables removed from a program's environment, what a CloudTrail import gives.
  - What the app's update check does, and that `nsh.json` grants no network.
  - The commands that read `sonde.toml`, `tencent-cos`, the paths on Windows.
  - Every `x-sonde-*` header a run can hold; the retry rule; the Native Shell pin.
- `sonde help check`: `--report-url` names `sonde share`'s page; `--init` no longer says it writes `[program]`.
- `show -f json`: a trial's `where` and `advice` are in the schema (held by a test), and `agents.md` says how to
  read `advice`.

### Changed

- **Each thing is said once in the docs, and linked elsewhere:** policies, safety, credentials, CI, sharing, the tour
  and the version files. contract.md no longer lists each major's breaks (CHANGELOG does). Resolved Native Shell
  findings moved to `docs/history`.
- CI checks that `docs/probes.md` is what the probe catalog makes.

## [24.0.1] - 2026-11-16

### Fixed

- **The fix loop:**
  - A finding fixed in part reads "less", not "fixed" and "new". A read written back, deletes one at a time and small
    writes are now identified by their bucket (identity rules 5; findings kept under rules 4 are made again).
  - A finding that fell under its threshold and then went away reads "fixed", and its return "back".
  - A run where nothing reached sonde fixes nothing and is never "the run before" (`since.empty`).
  - `sh -c X` and `bash -c X` are the same command as `X`.
- `show`, `check`, `compare` and `share` with no run named take the runs written with `-o` too.
- **Findings:**
  - The what-if total keeps one read of a key a cache and GET-alone both act on.
  - Small writes count objects, not PUTs.
  - A saving's share rounds like the share beside it.
  - A trial's "at …" names its first reason's request.
  - "12+ callers" only when there were more.
  - The footnote of a star only with a star.
  - A newline in a key is written out.
  - `compare` says "N still open", not "as above".
  - "an Apache Iceberg".
- **The app:**
  - A run written with `-o` is not offered Rename, Delete or Set as baseline; they all failed.
  - Every count is grouped ("1,500 requests"), in Chinese too.
  - Money under a millionth is written out, never "2.6e-7 USD".
  - Scrolling Output folds the run header.
  - Run with no command says why.
  - A reason given on press no longer reads "[object Object]".
  - In Chinese: History's new warnings are translated, "AWS profile" reads 配置文件, and a run with no commit is named
    by its time.
- **install.sh and the Action:**
  - install.sh takes the static build where glibc is older than 2.35 (RHEL 9, Amazon Linux 2023, Ubuntu 20.04),
    refuses Linux aarch64 there and says why, and never says "installed" for a binary that cannot start. The README no
    longer calls the binary static.
  - The Action's `run` input is run by bash as typed: `&&`, `|`, `>` and `cd x &&` are all recorded.
  - The Action's report is written in `working-directory`.
  - The merge-base's run is kept apart and is never "the run before" the pull request's.
  - The Action at `@v24.0` and `version: 24.0` install the newest 24.0.x.
- One endpoint's missing `ca-file` no longer stops every command: it is said when that endpoint is used.
- Docs:
  - the merge-base;
  - an earlier major's baseline;
  - the newest 6 runs;
  - `check -f json`'s `ok`;
  - the findings table;
  - `$XDG_DATA_HOME`.

### Removed

- A chart's "Save its rows as CSV" button: a button on every chart cluttered the cards. A run's data is
  `sonde show -f json`'s; Capacity keeps its own export.

## [24.0.0] - 2026-11-15

24.0 gives back what 21–23 took from view, finds the S3 mistakes people really make, and gates CI from the first pull
request. Finding identities (rules 4) and `[check] expect` change shape ([contract](docs/contract.md)).

### Changed

- **Nothing you read is lost.**
  - The run header stays open on every pane and at every size, folding only as you scroll: endpoint, date, commit, SDK
    and the run's sentence. Folded, latency says "median".
  - "Since the run before" names the finding that changed.
  - A bucket's tabs carry what is known: "Size · 176 MiB", "Incomplete uploads · 3" (marked when any is stale),
    "Layouts · …".
  - A program past its baseline is marked on its newest run in the sidebar.
  - A trial's verdict says where it turned ("at PutObject …"), its reason before its history.
  - The Time chart "Which kind of request got slow, and when?" is back as its own card.
  - A chart's (i) and CSV are quiet, never hidden.
  - An object says "Checksum: none stored" and "SSE: none reported".
  - A release now names every phrase the app stopped using (CI checks it against the last tag).
- **The sidebar says what sent each run's requests:** "boto3 · demo · 100 requests", "Lance, object_store · …", read
  from the user agents (an application before its SDK). `sonde runs` has a client column.
- **Findings for the mistakes people make:**
  - many small writes (→ fewer, larger objects);
  - deletes one at a time (→ DeleteObjects);
  - read-modify-write with no If-Match (→ a conditional write);
  - a missing key polled (→ back off, or a waiter).

  Each finding has fixes for boto3, JS, Go and Java and its money a month, on runs and on imports. A key read again and
  again is judged between its writes, with a floor of 10 reads saving 1%. Throttling is one kind; `obs.small` covers
  small multipart uploads; a one-time orphan is `obs.orphans` (1 time). `docs/cli.md` lists every finding with its fix.
- **CI from the first pull request:** with no stored baseline the Action records the merge-base in the same job (a
  `setup` input prepares it). A `--demo` run is never held to its waiting.
- **`[check] expect` takes a reason** (`expect = { "<identity>" = "<reason>" }`), shown in text, JSON, the PR comment
  and to agents, who leave such findings alone.
- **stale-list** is tried by default only on stores that are not AWS (AWS is strongly consistent; `--fault stale-list`
  still runs it).
- Runs written with `-o` elsewhere are listed in `sonde runs` and the app.
- **Interface:**
  - one clock, in the locale's hour cycle;
  - the least useful words are cut first;
  - Run, Record and Save say why on press instead of sitting disabled;
  - the sidebar toggle always toggles;
  - first-run labels are whole;
  - Linux Chinese is set in an SC face;
  - Buckets' objects table fills its pane;
  - an import from several principals says "from N callers";
  - counts are grouped everywhere ("87,139"); "probed ids 1–128".
- Native Shell at its main (32f1635): Windows IME placement in Settings, terminal resizing, Linux focus.

### Removed

- `high-contrast` in config.toml (the system's contrast is followed).
- The sidebar's "stays open here" refusal (`sidebar.held`): the toggle acts.
- `obs.orphans.one` (folded into `obs.orphans`); the `[check] expect` list form.

## [23.0.1] - 2026-11-15

### Fixed

- A run in the sidebar says again where it went and how many requests it sent (`demo · 18 requests`), beside what
  tells it from its neighbours; 23.0.0 showed one or the other.
- Compare's cost tile reads "Request cost" again (23.0.0 showed the two-store sentence's placeholders).
- An amount under a cent is written in two figures (0.0040 USD), never "<0.01".

## [23.0.0] - 2026-11-15

23.0 makes sonde an agent's tool, answers "will it work on that store?" truthfully, says cost a month, and calms the
interface. JSON outputs change shape ([contract](docs/contract.md)).

### Changed

- **For coding agents.** `show -f json` is the compact answer by default (a 15,100-request run: 6.6 MB → 6.7 KB; a
  109,800-line access log: 70 MB → 9 KB); `--all` is the whole. A finding carries its `kind`, what it saves in money,
  its callers as file, line, function and the code line, and the fix for the run's own SDK only; the run carries the
  command that verifies a fix. `docs/agents.md`, `llms.txt` and a line in `sonde --help` say the loop.
- **"✓ fixed" is honest.** When a rerun did much more work (requests 1.5× or more), no saving is counted and that is said.
- **Will it work on another store?** Replay first writes stand-ins for what the run read but did not write, so a job
  that reads its input replays with no false differences. It ends with what the program relies on (checksums,
  conditional writes, ranges, multipart, …) and how the store answers each, and each store's request cost. The app
  asks it from a run: ⋯ › On another store….
- **Money a month.** An import projects a month from its own span; a run uses `[program] runs-per-month`. Findings are
  ordered by what they save, each with its saving a month; the list ends with their total.
- An imported request's caller is its requester (the IAM principal). `compare` names both endpoints when they differ.
- **The interface, calmer:**
  - one surface level: tables fill their pane, no heading over a titled card;
  - the run header folds to one line on short panes and on Time and History;
  - "Since the run before" is one sentence with a Compare link;
  - dialogs sit under the title bar and grow with their content;
  - the inspector stays beside the table down to 780 pt;
  - pressable tiles look pressable;
  - row actions are quiet, never hidden;
  - sidebar rows say two things;
  - long identifiers stay on one line and copy on press.
- **Controls that did nothing now act:**
  - a chart pressed with no pointer over a mark (or with Return);
  - the chart's (i);
  - the title bar's place;
  - the sidebar toggle;
  - the Run folder field's icon (a folder dialog).
- A plan's count is typed only above 100 items (or for a lifecycle); below that, a plain confirm.
- Native Shell at its main (e4749c9): a side panel is a named modal dialog; inline code in prose keeps proportion.
- The demo store answers CreateBucket. Probe text says no `Some(400)`, and its summary counts every probe.

### Removed

- `show --summary` (it is the default now) and its schema.
- The app's Settings compatibility dialog and its probe screens: compatibility is asked from a run; `sonde probe` stays
  the full catalogue.

## [22.0.0] - 2026-11-15

22.0 is the smaller sonde: fewer commands, flags, files, words and doors, each finished. It reads no data of earlier
versions and keeps no old names ([contract](docs/contract.md)).

### Changed

- A recording is a **run** everywhere: `sonde runs` (it lists by itself), the `runs/` folder, `"run"` in JSON, the
  file format `sonde-run`, the app's Runs area. `sonde layout` has no `inspect`.
- Plain `run` and `proxy` record under `allow`; `--trial` and `--again` under `no-delete`, which refuses only deletes,
  aborts and lifecycle, policy and versioning changes.
- With no endpoint configured, `run` goes where an AWS SDK would (the default chain and region). A bucket in another
  region is signed for it, cached per bucket.
- A program is `--name` / `[program] name`, else what its command runs: `sh -c`'s command, a container's image,
  `python -m`'s module.
- `sonde` alone says where to start; `run --demo` shows a finding, its line, its fix, and the job fixed.
- More clients reach sonde with nothing set: s5cmd (`S3_ENDPOINT_URL`), `docker run` / `podman run` (host network,
  variables by name). When nothing arrives, the program's own client is named first.
- `share` writes one HTML file holding the app's own views and Time pane; two runs open on Compare.
- Every command that reports writes `text` and `json` (`run` leaves stdout to its program); `check` adds `markdown` and `github`. Destructive commands are a dry run,
  then `--yes`. Costs under a cent are said as a share; probe failures give their reason.
- All state beside the runs is in the folder's one index, under one lock, replaced durably.
- Charts, every one kept and shown:
  - correct on large runs (the heat map counts every request);
  - zoom draws the stretch's own detail;
  - throttles have their own colour, and a failure bar opens its requests;
  - latency bands on a log scale, rates with units;
  - computed sentences on Compare, trends, Capacity, the live panel and trials;
  - new: Compare over time, errors and p95 trends, bytes by month written, Group by key;
  - colour-blind safe pairs; sparklines in the terminal.
- The app: a finished run opens on its own view; one door to each place; Buckets in four sections, all on the keyboard;
  compatibility is checked from an endpoint in Settings.
- A million requests: `show` in about 350 MiB (was 1.1 GiB), `compare` of two in about 0.5 GiB (was 1.36); a
  record is 96 bytes. Signed chunked uploads stream. `show -f json` lists requests only with `--requests`.
- Latest dependencies: reqwest 0.13 (the operating system verifies certificates), RustCrypto 0.11, rand 0.10,
  rcgen 0.14, toml 1; Rust 1.97; Native Shell at its main; macOS CI on macOS 26. The SDK smoke run uses the latest
  boto3, JS, Go and Java SDKs with nothing forced, plus the AWS CLI, its image through `docker run`, polars and `--tls`.

- Inside: phrases live once, in `app/locales`, which Rust reads too; the analysis is its own crate (`sonde-analysis`)
  beside the proxy; a trial runs through one flow for the CLI and the app.

### Removed

- `share --serve`, `--port`, `--html`, `--otlp`, `--to` and the static site; all OTLP.
- `proxy --rotate/--alert`, `import --follow/--every/--alert`; `import s3://` is one pass that carries on from the last.
- `--confirm`; `check --max-cost`, `--max-p95`, `--no-new-warnings` (a baseline always forbids new warnings).
- CSV and the other Markdown outputs; reading sessions of earlier formats; the no-delete ledger and injected headers.

### Fixed

- `check` fails a run of no request ("nothing reached sonde").
- A 503 retried away is a note, not a warning; `max-errors` counts requests that failed after their retries.
- A hot key keeps its finding when some reads were throttled.
- A recording that could not write says so.
- A chart sentence on few requests says so.
- `--tls` certificates are accepted by Python 3.13's strict default.
- While a program runs, Run shows its requests live.
- The toolbar's endpoint opens with a press anywhere on it, not only on its arrow.
- `show -f json` of a run with 20 or more requests of a kind holds to its schema (`few` is left out when false).
- `show` of a million is linear again (60 s → 8.5 s).
- The Action passes over a baseline an earlier sonde wrote (the first CI run after upgrading has none, not a
  failure).

### Not in this release

- The macOS app is not signed with a Developer ID or notarized, and Windows has no Authenticode: the steps are in CI,
  waiting for the keys.

## [21.0.0] - 2026-11-14

21.0 removes and renames without notice: a break comes in the major that makes it ([contract](docs/contract.md)).

### Changed

- The app, refined on Native Shell's main: every size with its line, Chinese at 12 pt, motion and press feedback,
  colour only on marks, no boxes inside cards, actions on hover, one header with one primary, dialogs of two widths
  that keep their size, a narrower sidebar at the least window.
- Charts: labels off the data, titles across the card, shorter legends of drawn marks only, failure charts fitted to
  their failures, chart icons on hover. Every chart is kept.
- A program's key leaves out only dates, times, UUIDs and ids; when its command changed, the fix loop says so and
  counts no saving.
- `show`, `compare`, `share`, `check` and `import s3://` choose the run and the budget by one rule; a `sonde.toml`
  applies to its own program only.
- `--again` implies `--trial`.

### Removed

- `operations[].kind` is `operations[].shape` (`kind` is only the S3 call); `check --program-exit`.

### Fixed

- A key rewritten between reads, or not found, gets no cache advice; a prefix written between listings is not
  "listed again"; a chain breaks at a request that needs the one before.
- A request the policy refused is named, with its policy and `--policy allow`; SIGTERM is said; `sessions` shows each
  run's exit.
- `-o` refuses an existing file in `import` and `share` too, unless `--force`; nothing to import is bad data (65).
- `compare` of two imports no longer contradicts itself or shows unknown waiting; `check --init` warns on a run of
  no requests.
- Bucket tools: costs under a cent, no empty uploads table, lifecycle rules as readable lines.
- Session files are named by their program; deleting a session no longer breaks the list; Open the demo is offered
  whenever the demo is not in use.
- The tour fails what it cannot reach and is approved on Linux, macOS and Windows; CI runs the tour's variants side
  by side and caches Native Shell's build.

## [20.0.0] - 2026-11-14

20.0 breaks without a 19.x announcing it, by the owner's decision ([contract](docs/contract.md)). It reads 19.0's
sessions. From here a break is announced one version ahead.

### Changed

- One name for each thing: an S3 call is a `kind` (`requests[].kind`, `summary.kinds`, `show --by kind`); sessions
  are written in format 2.
- A program is its name, else its command with what changes between runs (dates, numbers, ids) left out, so a
  job run with a new `--date` keeps its baseline.
- Findings keep their identity across runs when keys hold `key=value` parts, numbers or ids (identity rules v2);
  less, more and open are judged by a finding's count.
- `sonde demo` is `sonde run --demo` (without a command, the tour); `--allow-writes` is `--policy allow`; `prune`
  confirms with `--confirm COUNT`; every flag has help.
- `record-policy` and `name-callers` move to `sonde.toml` (`[record]`); `config.toml` keeps what sonde keeps.
- The contract promises figures, ids and exit codes, not display text.
- The interface: every Time chart says in a sentence what it shows, computed from what it draws; a clean run never
  shows "Broke"; sonde's own answers are one colour; the header folds at the least window.
- Releases publish CI's green build of the same commit; main builds and tours Linux, macOS and Windows; the Action
  at a branch or commit installs its own major, and is tried live after each release.

### Fixed

- `check` fails a run whose program failed, and never checks another program's session.
- `compare` reads more requests as "more", not "less"; after a program's first run it says there is none before.
- `run`: an unknown option or no endpoint exits 64; `-o` refuses an existing file without `--force`; a command
  that cannot start leaves no session; SIGTERM exits 143 and says so.
- Replay never creates or deletes a bucket, and refuses one that is not there before sending anything.
- Control characters in keys and program text are escaped wherever sonde prints.
- `import s3://`: an upload completed in a later pass is not called unfinished; a cut CloudTrail document is bad
  data (65).
- The proxy forwards `.` and `..` key segments as sent; no-delete lets a program remove what it made in the same
  recording.
- Trials say "did not break" only when every scenario was judged; `--again` keeps the trial's flags.
- The tour shows committed sessions where it draws measured figures, so no picture is exempt; budgets gate on
  peak memory.

## [19.0.0] - 2026-11-13

19.0 drops compatibility with every earlier version: no aliases, shims, migrations or old names. The contract
([docs/contract.md](docs/contract.md)) starts here. Releases 0.1 to 18.0: [docs/history/changelog-0-18.md](docs/history/changelog-0-18.md).

### Added

- `sonde run --demo -- <command>`: the program against the built-in store `sonde demo` uses; no account or secrets
  (its times are not meaningful, and it says so).
- `install.sh` takes a major (`SONDE_VERSION=19`: the newest 19.x); the Action's `@v19` installs the newest 19.x.

### Changed

- The fix loop: a finding keeps one identity across runs of a program, however its keys or paths are numbered;
  a failed run is never compared; "fixed" says in which run, and "back" when it returned; "less" is judged by
  requests, not time.
- Run: one band in two rows; "Since the run before" says what was fixed, back or less, with the requests saved
  against those predicted. Trials say each piece of advice once and their history as a sentence.
- One failure is one colour everywhere; tiles never cut a figure; compare keeps five tiles abreast when wide.
- CI runs once per change and reuses its builds at release; macOS and Windows pictures run nightly.

- JSON: `busyMs` is `waitingMs`, `episodes` is `operations` (`episodesTotal` is `operationsTotal`), everywhere;
  every schema in `docs/schemas` follows.
- `compare` writes counts with separators, as `show` does (`1,000,000`).
- A replay always writes under a prefix of its own and removes what it wrote.
- A release made without the signing keys says what it skipped on its page, not only in its log.

### Removed

- The commands folded in 18.0: `watch`, `export`, `replay`, `diff`, `mpu`, `du`.
- `--log-out`, `--read-only`, `--no-delete`, `share --json` (now unknown flags); `run --callers` (the default);
  `compare --replay --in-place` and `--keep`.
- Reading what versions before 18.0 kept: the files beside sessions (`.summary.json`, `.trials.json`, `.exit`),
  `config.toml`'s `read-only`, `reqlog-*` and `stale-upload-days`; the app's reading of pages and verdicts made
  before 15.0 and 16.0.
- Homebrew: the formula, the cask and the tap's update.

### Fixed

- Two runs at once no longer write over one session, index or findings file (each is held while written).
- `show` of a large session takes no more memory than 17.0 did.
- `replay` compares keys and bytes, not only counts; `check --program-exit` fails a job its program failed.
- Exit codes: a closed stdout, `layout --kind` of nothing, `prune` dry run (4); `endpoints add --replace`.
- Two programs of one name are told apart in Programs.

- `uses: hxddh/sonde@v18` found no tag: each release now moves its major tag (`action-tag.yml`).
