# Hosting modes, serverless and server-sent events for Kin

## 0. The owner's two messages, answered

**"or server sent events? they just extended how long lambdas can run. serverless is an advantage."** The
remark is correct and three days old: on 19 November 2026 AWS raised the timeout of ordinary on-demand Lambda
functions (now called *Event Functions*) from 15 to 30 minutes, after raising asynchronous invocations on Lambda
Managed Instances to 90 minutes on 9 September 2026 **[V]** (section 3). SSE is a right push channel for Kin,
since JMAP's standard push is an EventSource stream (RFC 8620 §7.3): the box and cluster modes serve it beside
WebSocket.
On Lambda, though, an open stream is a running, billed function (about $1.44 per user-month at 8 hours a day)
that holds one of the account's 1,000 default concurrent executions and keeps running after the browser leaves.
Serverless Kin should push through AppSync Events or API Gateway WebSocket (under a cent per user-month) plus Web
Push, and use SSE on Lambda only as short `closeafter=state` requests. Serverless is an advantage for idle
deployments (about $1.50 a month against $17 to $21 for the smallest recommended box) and for bursts. It is not
cheaper for a deployment used every day unless the database bills per request (Aurora DSQL), and it cannot
receive mail by itself: on AWS that takes SES, which reads every inbound message in plaintext and answers the
sender before Kin's code runs.

**"or perhaps it has modes / diffrent hosting techniqes."** Yes: one codebase, one binary, one published image,
and several hosting modes that differ only in adapters selected by configuration. Recommended modes, in build
order: (1) **box**, the Docker image with everything in-process, which is also the product's demo and its
cheapest real deployment on all three clouds; (2) **cluster**, the same image run as N stateless instances with
managed Postgres, object storage and Postgres `LISTEN/NOTIFY` as the bus; (3) **AWS hybrid**, HTTP, jobs and push
on Lambda with SES for outbound and a $7 always-on SMTP edge running the same image in the `smtp-in` role; (4)
**AWS full serverless**, the same but with SES receiving instead of the edge, for deployments that must cost
nothing when idle and accept SES as a plaintext reader; (5) **Azure Container Apps**, the box image on a
platform that scales and patches the host. DigitalOcean has nothing that can run Kin serverlessly (no Rust
functions, no SMTP on App Platform), so it gets box and cluster only. Two process shapes (all roles in one
process, or one role per process) plus platform adapters is the pattern that survives; products that grew a
middle mode are removing it (section 10).

---

## 1. How to read this

Research report, 2026-11-22. Scope: `briefs/hosting.md` (the AWS Lambda change, server-sent events, serverless
building blocks on DigitalOcean, AWS and Azure, mail without a server, the serverless database, the hosting
modes, one codebase for all of them, prior art), extended by the later requirements R15 to R21 where they touch
hosting. A previous agent on this brief downloaded most of the provider documentation used here into
`scratch-hosting/` and was cut off before writing; this report is built on those downloads, re-read today, plus
the pages fetched today that were missing (SES receiving and Mail Manager, API Gateway streaming, CloudFront
origin timeouts and flat-rate plans, Cloud Run, Electric, Braid, the Terraform AWS provider changelog).

Prices are list prices in USD, AWS `us-east-1`, Azure `eastus`, DigitalOcean global, read today. Always-on
resources use 730 hours a month; per-second arithmetic uses a 30-day month (2,592,000 s). Every cost figure shows
its arithmetic or points to the script that computed it (`scratch-hosting/calc/costs.py`).

| Marker | Meaning |
|---|---|
| **[V]** | I read the primary source in this session: the provider's documentation, announcement, price-list file, a crate's registry record or a repository file. This includes pages the previous agent or a sibling agent downloaded today into the scratch directories, which I re-read; the path is given where it helps |
| **[V2]** | A secondary source or a search-result summary, not read line by line |
| **[M]** | Measured today by a sibling agent (named) |
| **[R]** | Recalled, not checked today |
| **[I]** | My inference or estimate; the reasoning or arithmetic is shown |
| **[A]** | An assumption |

Sibling reports read: `mail.md`, `jmap.md`, `product.md`, `conventions.md`, `inspiration.md`, and skims of
`kith.md` and `cryptpad.md`; and, published while I worked, `cloud.md`, `e2ee.md`, `realtime.md`, `storage.md`,
`client.md` and `collab.md` (both revised), with the hosting-relevant parts of `api.md`, `dns.md`, `offline.md`,
`versioning.md` and `ecosystem.md`. I also used the realtime agent's WebSocket and SSE measurements
(`scratch-realtime/wsbench/`). Section 14 lists where this report agrees or disagrees with each.

Terms. *Box*: one process (one container) with every role in it. *Cluster*: the same image run N times with
managed Postgres, object storage and a bus. *Serverless*: request- or event-scoped compute that scales to
zero. *Edge*: a small always-on instance that only speaks SMTP. "Hosted mode" in `requirements.md` (an org
lets the server decode its data) is a data mode, not a hosting mode. Every hosting mode below serves sealed
accounts; hosted accounts also need server-side search, which the serverless mode on DSQL lacks until search
segments can live in the bucket (7.4).

---

## 2. Findings that decide the design

1. **The Lambda change is real and three days old.** 30-minute Event Functions (19 Nov 2026), 90-minute
   asynchronous and event-source invocations on Lambda Managed Instances (9 Sep 2026), durable functions that
   checkpoint and run for up to a year (2 Dec 2025, Rust SDK 1.0.0 published 19 Nov 2026), response streaming up to
   200 MB (31 Jul 2025), API Gateway REST streaming for 15 minutes (19 Nov 2025), and two new form factors:
   **Web Functions** (12 Oct 2026, a plain HTTP server on Lambda, Node.js and Python only) and **MicroVMs**
   (July 2026, per-user sandboxes up to 8 hours) **[V]**.
2. **Rust is fully supported on Event Functions and Managed Instances, not on Web Functions.** Rust became
   generally available on 14 Nov 2025 on the OS-only runtime; Managed Instances added Rust on 13 Mar 2026. Web
   Functions run `nodejs24.x`, `nodejs26.x` and `python3.15` (preview) only, and AWS's own Lambda Web Adapter
   README says to keep using the adapter for other runtimes "until Lambda Web Functions supports them natively"
   **[V]**. Rust cold starts are the smallest on Lambda: about 17 to 22 ms of init for a trivial function, 330 to
   350 ms caller-side for one that links the AWS SDK **[V]** (3.4).
3. **Holding an SSE connection in an Event Function costs about 175 times more than in a managed socket
   service**: $1.44 against $0.008 per user-month for API Gateway WebSocket and $0.004 for AppSync Events, for 8
   hours a day (4.6). The streamed response is also "not interrupted or stopped when the invoking client
   connection is broken" and is billed for its full duration **[V]**.
4. **Azure Front Door does not support server-sent events** ("Front Door doesn't support Server-Sent Events
   (SSE)") **[V]**. Every other edge passes SSE if it is configured not to buffer and a keepalive arrives inside
   the shortest idle timer on the path; CloudFront's is 30 seconds between packets by default **[V]**. A 25-second
   ping fits every edge measured here.
5. **Web Push cannot be a silent sync trigger in Chrome and Edge**: both reject a subscription unless
   `userVisibleOnly` is true **[V]**. Web Push is for notifications the user sees (new mail, invitations,
   reminders), never for "something changed, resync".
6. **SES receives mail in 22 regions, up to 40 MB per message into S3, at $0.10 per 1,000 messages**, checks
   SPF, DKIM and DMARC and optionally scans for spam and viruses, and acts on none of it: verdicts arrive as
   headers and notification fields **[V]**. One catch-all receipt rule covers every verified domain. It answers
   the sending server before Kin runs, so `mail.md` D11 ("everything decided before the final 250") and
   `e2ee.md` D3 ("seal ... only then answer 250") cannot hold in that mode (6.4).
7. **SES inbound is the most expensive line of a serverless deployment at scale.** At an assumed 1,000 inbound
   messages per user-month it costs $128 a month for 1,000 users; a $7.36 always-on edge instance handles the
   same traffic, and it is cheaper from about 74,000 messages a month, roughly 74 users (6.8).
8. **SES overrides the Message-ID header and tells senders not to DKIM-sign Message-ID, Date, Return-Path or
   Bounces-To** **[V]**. Kin's signing profile for SES relaying must exclude them, and Kin must record SES's
   message id to thread replies.
9. **Azure has no inbound mail service and Azure Communication Services Email is being retired**: "Azure
   Communication Service only supports outbound emails", and the whole ACS offering was announced for retirement
   on 23 Sep 2026, effective 30 Sep 2028 **[V]**. `cloud.md` lists ACS Email as Azure's relay; it should not be
   a default for a new product.
10. **No Postgres on Azure scales to zero any more**: Flexible Server only stops by hand, HorizonDB is in public
    preview without scale-to-zero, and Neon deprecated its Azure regions on 7 Apr 2026 **[V]**. On AWS, Aurora
    Serverless v2 pauses after 5 minutes to 24 hours idle and resumes in about 15 seconds (30 s or more after a day
    asleep); an attached RDS Proxy prevents the pause **[V]**. Aurora DSQL has no idle compute charge at all
    (storage only, $0.33 per GB-month, 100,000 DPU free) but is not full Postgres: no PL/pgSQL, no triggers, no
    temporary tables, optimistic concurrency, 3,000 rows and 10 MiB per transaction **[V]** (7).
11. **Aurora's new express configuration (25 Mar 2026) removes the VPC**: an internet access gateway speaks the
    PostgreSQL wire protocol with IAM authentication, so Lambda functions reach Postgres with `sqlx`, no NAT
    gateway and no proxy **[V]**. A warm Lambda's idle connection still counts as a user connection and keeps the
    database awake, so Kin must close or time out idle sessions (`idle_session_timeout`) [I].
12. **Local-first hides the worst serverless cost**, the 15 to 30 second database resume: the client renders from
    its local replica at once and syncs when the server answers [I]. It does not hide it for inbound mail or
    for SMTP-level decisions.
13. **AWS published an official emulator, CC0-licensed and written in Rust, with an embedded mode for tests that
    use the AWS SDK for Rust**; LocalStack has required an account and an auth token since 23 Mar 2026 **[V]**.
    Every AWS adapter can be tested in CI without an AWS account (9.4).

---

## 3. What AWS changed, and what Lambda can do for Kin

### 3.1 Timeline, 2025 to 2026

| Date | Change | Source | |
|---|---|---|---|
| 29 Apr 2025, effective 1 Aug 2025 | The INIT (cold start) phase is billed for every configuration. It already was for custom runtimes such as Rust's, so nothing changes for Kin | AWS Compute Blog, "AWS Lambda standardizes billing for INIT Phase" (`agent-prior/raw/aws/blog-init-billing.txt`) | **[V]** |
| 31 Jul 2025 | Response streaming: default maximum streamed response 200 MB, up from 20 MB | What's New (`txt/lambda-stream-200mb.txt`) | **[V]** |
| 14 Nov 2025 | Rust support generally available, "backed by AWS Support and the Lambda SLA", all Regions including GovCloud and China | What's New (`agent-prior/raw/aws/whatsnew-2025-11-lambda-rust.txt`) | **[V]** |
| 19 Nov 2025 | API Gateway REST APIs stream responses: "extended integration timeouts up to 15 minutes", payloads above 10 MB | What's New `aws.amazon.com/about-aws/whats-new/2025/11/api-gateway-response-streaming-rest-apis/` | **[V]** |
| 2 Dec 2025 | Lambda durable functions: checkpoints (`step`), waits without compute charges, executions of up to one year; launched in US East (Ohio) for Python and Node.js | What's New (`txt/lambda-durable-whatsnew.txt`) | **[V]** |
| 13 Mar 2026 | Lambda Managed Instances (Event Functions on Lambda-managed EC2 in the customer's account) support Rust | What's New (`agent-prior/raw/aws/whatsnew-2026-03-lmi-rust.txt`) | **[V]** |
| 31 Mar 2026 | App Runner moves to maintenance (no new customers from 30 Apr 2026); WorkMail enters sunset, end of support 31 Mar 2027 | What's New, WorkMail end-of-support page (`agent-prior/raw/aws/`) | **[V]** |
| 7 Apr 2026 | Response streaming available in all commercial Regions | What's New `.../2026/04/aws-lambda-response-streaming/` | **[V]** |
| 10 Jul 2026 | Lambda MicroVMs: Firecracker sandboxes from a Dockerfile, per-MicroVM HTTPS endpoint, suspend and resume, up to 8 hours | AWS Compute Blog (`txt/lambda-microvm-blog.txt`) | **[V]** |
| 9 Sep 2026 | 90-minute timeout for asynchronous and event-source invocations on Managed Instances; durable executions on them run up to a year | What's New (`txt/lambda-90min-whatsnew.txt`) | **[V]** |
| 12 Oct 2026 | Lambda **Web Functions**: "your code listens on a port and handles requests as it would on any HTTP server", multi-concurrent, active-CPU billing, multi-Region endpoints. Existing functions renamed **Event Functions** ("a naming change only") | What's New and AWS News Blog (`agent-prior/raw/aws/whatsnew-2026-10-web-functions.txt`, `txt/lambda-webfn-blog.txt`) | **[V]** |
| 4 Nov 2026 | Terraform AWS provider 6.72.0 adds `aws_lambdaweb_function`, `aws_lambdaweb_function_endpoint`, `aws_lambdaweb_function_revision`; MicroVM, Mail Manager and DSQL resources already exist | `hashicorp/terraform-provider-aws` CHANGELOG.md (fetched today, `tf2/`) | **[V]** |
| **19 Nov 2026** | **30-minute timeout for on-demand Event Functions**, "doubling the previous 15-minute limit for synchronous, asynchronous, and event source mapping (ESM) invocations"; synchronous invocations on Managed Instances also 30 minutes | AWS Compute Blog, "Announcing 30-minute timeout for on-demand AWS Lambda Event Functions", 19 Nov 2026 (`txt/lambda-30min-blog.txt`); quotas page and timeout page now say 1,800 s (`txt/lambda-limits.txt`, `txt/doc-configuration-timeout.txt`) | **[V]** |
| 19 Nov 2026 | `aws-durable-execution-sdk` 1.0.0 for Rust (Apache-2.0, MSRV 1.94.1, repository `aws/aws-durable-execution-sdk-rust`) | crates.io API, fetched today | **[V]** |

### 3.2 The limits that matter, by form factor

| | Event Functions, on demand | Event Functions on Managed Instances | Web Functions | MicroVMs |
|---|---|---|---|---|
| Maximum run time | 1,800 s (30 min), synchronous, asynchronous and ESM **[V]** | 30 min synchronous; 5,400 s (90 min) asynchronous and ESM, except Amazon MQ and DocumentDB **[V]** | `timeoutSeconds` 3 to 900 s, default 30 s; "for a streaming response, the timeout bounds the whole stream" **[V]** | 8 hours running plus suspended, not adjustable **[V]** |
| Durable execution | Up to 1 year when invoked asynchronously; 30 minutes when invoked synchronously, through a function URL or by ESM **[V]** | 1 year asynchronous; 90 min ESM **[V]** | n/a | n/a |
| Init | 10 s **[V]** | 15 min **[V]** | 10 s for the server to start listening **[V]** | From a snapshot |
| Concurrency | One request per environment; 1,000 concurrent executions per Region by default, raisable to "tens of thousands"; +1,000 environments per 10 s per function **[V]** | Many per environment; Rust default 8 per vCPU; 3 instances started by default for AZ resilience **[V]** | 64 per environment by default (1 to 128); 2 Arm64 vCPU and 2 GB per environment **[V]** | 150 to 600 connections and 40 to 160 requests per second per MicroVM **[V]** |
| Payloads | 6 MB request and response (synchronous); 200 MB streamed response; 1 MB asynchronous; 1 MB for request line and headers **[V]** | Same | Request headers 128 KiB; package 512 MB unzipped **[V]** | n/a |
| Streaming | Function URL in `RESPONSE_STREAM` mode, `InvokeWithResponseStream`, API Gateway REST proxy. First 6 MB uncapped, then 2 MB/s. "Streamed responses are not interrupted or stopped when the invoking client connection is broken. Customers are billed for the full function duration" **[V]** | Supported (Lambda Web Adapter has an LMI streaming example) **[V]** | Native **[V]** | HTTPS, WebSocket and gRPC to the MicroVM **[V]** |
| Runtimes | Managed runtimes; OS-only `provided.al2023` for Rust; container images up to 10 GB; zip 50 MB zipped (API), 250 MB unzipped **[V]** | Rust with `lambda_runtime` ≥ 1.1.1 and the `concurrency-tokio` feature, MSRV 1.84.0 **[V]** | `nodejs24.x`, `nodejs26.x`, `python3.15` (preview); Arm64 only; zip only **[V]** | Any Dockerfile on the `al2023` MicroVM base **[V]** |
| Ingress | Function URL (public internet only, IAM or no auth, CORS), API Gateway, ALB, event sources **[V]** | Event sources and synchronous invoke | One HTTPS endpoint, port 443 only, IAM or application auth; custom domain only through CloudFront **[V]** | A per-MicroVM HTTPS URL that needs a proxy auth token header **[V]** |
| Scale to zero | Yes | No | Yes | Suspend and resume |
| Price (Arm, us-east-1) | $0.0000133334 per GB-second, $0.20 per million requests; free each month: 1 million requests and 400,000 GB-s; streamed bytes $0.008 per GB beyond the first 6 MB of each response, 100 GB free **[V]** | EC2 price plus a 15% management fee, $0.20 per million requests **[V]** | Active vCPU $0.0000276944 per vCPU-second, memory $0.0000036667 per GB-second for the life of the environment, $0.30 per million requests **[V]** | vCPU $0.0000276944 per second and memory $0.0000036667 per GB-second while running; snapshot write $0.0038 and read $0.00155 per GB; storage $0.08 per GB-month **[V]** |

Two further details matter for Kin. *Tenant isolation mode* gives each tenant id its own execution environments
(charged per environment created), but "is not supported with Event Functions that use function URLs,
provisioned concurrency, or SnapStart, or with Event Functions that run on Lambda Managed Instances" **[V]**; it
would suit an org that switched on hosted (decoding) mode, behind API Gateway. And synchronous callers apply
their own limits: "If another AWS service invokes your function synchronously, that service applies its own
timeout" **[V]**, so API Gateway HTTP APIs still cut at 30 s [R] and REST APIs at 15 minutes when streaming
**[V]**.

### 3.3 What I could and could not confirm about the owner's remark

Confirmed by reading AWS's own pages today:

- The 19 Nov 2026 Compute Blog announcement of the 30-minute timeout, and the same 1,800-second value on the
  Lambda quotas page and on "Configure Lambda Event Function timeout". The blog's Table 1 gives every
  combination (on demand, Managed Instances, with and without durable execution) **[V]**.
- The 9 Sep 2026 What's New post for the 90-minute Managed Instances timeout **[V]**.
- The quotas page's opening sentence: "Code can run for up to 30 minutes in a single invocation (up to 90 minutes
  for Lambda Managed Instances functions invoked asynchronously or through any event source mapping except Amazon
  MQ and Amazon DocumentDB)" **[V]**.
- The exceptions: Amazon MQ, DocumentDB, and Kafka mappings created before 19 Nov 2026 without provisioned mode
  stay at 14 minutes; SQS visibility timeout should be at least six times the function timeout **[V]**.

Not confirmed:

- I did not find a What's New entry for the 19 Nov change in the downloaded pages; the blog, the quotas page and
  the timeout page agree, which is enough.
- No page I read says whether a function-URL stream has a cap of its own below the function timeout. I assume
  the function timeout (now up to 30 minutes) is the only cap [A].
- Whether writing to a stream whose client has gone away returns an error to the function. The streaming page
  says only that the response is not interrupted and is billed in full, so Kin must cap its own stream lifetime
  [I].
- Whether Web Functions will ever accept an OS-only or custom runtime. AWS says "today, Lambda Web Functions
  supports the Node.js runtime" and the adapter README implies native support for other runtimes is planned;
  no date **[V]**.
- Official runtime support for durable functions in Rust: the overview says the SDK "is available for
  JavaScript, TypeScript, Python, Java, Go, Rust, and C# (.NET)", but the supported-runtimes page lists only
  Node.js, Python, Java and .NET managed runtimes plus container images **[V]**. With the 1.0.0 Rust crate it
  probably works on `provided.al2023`; I did not test it.
- API Gateway's price for streamed bytes; the announcement points to the pricing page, which I did not read.

### 3.4 Rust on Lambda

| Piece | State on 2026-11-22 | |
|---|---|---|
| Runtime | No dedicated Rust runtime is needed: build a binary named `bootstrap` and deploy it on the OS-only runtime `provided.al2023`, which AWS patches **[V]** | AWS docs "Building Lambda Event Functions with Rust" |
| `lambda_runtime` | 1.5.0, 2026-10-21, Apache-2.0. `run_concurrent` for Managed Instances behind the `concurrency-tokio` feature; spawns `AWS_LAMBDA_MAX_CONCURRENCY` Tokio workers, otherwise behaves like `run` **[V]** | crates.io record and docs.rs page saved today |
| `lambda_http` | 1.3.2, 2026-10-21, Apache-2.0. Turns API Gateway, ALB and function-URL events into `http::Request`; `run`, `run_with_streaming_response`, `run_with_streaming_response_concurrent`, `StreamAdapter`; depends on `axum-core` 0.5 **[V]** | same |
| `aws_lambda_events` | 1.2.1, MIT **[V]** | crates.io |
| `cargo-lambda` | 1.9.2, 2026-08-21, MIT; "a third-party open-source extension to the Cargo command-line tool" in AWS's words; builds, cross-compiles (Zig), `watch` emulates the Runtime API locally, `invoke`, `deploy` **[V]** | crates.io, AWS docs, saved docs pages |
| Lambda Web Adapter | 1.1.0, 2026-09-18, Apache-2.0. Ships as a layer or a binary copied into `/opt/extensions`; no longer published to crates.io ("New development ships only as the binary/layer"). Runs an unmodified HTTP server (it has Rust Axum and Actix examples) on Event Functions, supports response streaming, Managed Instances, SnapStart hooks and non-HTTP triggers posted to `/events` **[V]** | `aws/aws-lambda-web-adapter` README and Cargo.toml saved today |
| Web Functions | Not for Rust (3.2). A Node.js entry file that spawns a Rust binary bound to `AWS_LAMBDA_HTTP_ENDPOINT` is conceivable, since native dependencies built for Linux arm64 are allowed, but nothing documents it and I did not try it **[I]**. Kin's plain-listener mode (`kin serve --listen $ADDR`) will work there unchanged when native support arrives | |
| Durable functions | `aws-durable-execution-sdk` 1.0.0 (3.1). Not needed by Kin's design (jobs are idempotent and short), but useful for multi-day work such as a mailbox import that waits on a remote server **[I]** | |
| Container images | Supported up to 10 GB; Lambda pulls from Amazon ECR, so the published GHCR image has to be copied to ECR (or served through an ECR pull-through cache) [R] | |

Cold starts. The continuously running `lambda-perf` benchmark (dataset generated 2026-11-22 14:00 UTC) gives
average init for a trivial Rust function on `provided.al2023` of 17 to 22 ms as a zip and 26 to 36 ms as a
container image, against 103 to 136 ms for `nodejs24.x` zips and 88 to 110 ms for `python3.14` zips **[V]**. The
independent `lambdabench.dev` measures the whole wait at the caller: a 0.49 MB Rust zip cold-starts in 135 to 151
ms, of which 105 to 119 ms is code download and environment start that no Lambda metric reports; a Rust function
linking the AWS SDK and Smithy (5.9 MB zipped, 11.6 MB unzipped) cold-starts in 329 to 352 ms with 87 to 89 ms of
init, and answers warm in about 42 ms caller-side; download cost grows "very roughly 3-8 ms/MB" beyond a few MB
**[V]**. Expectation for Kin's HTTP function [I]: 250 to 450 ms cold, 15 to 50 ms warm, plus the first database
connection (a TLS handshake and an IAM token, a few tens of milliseconds, or 15 to 30 s if Aurora is paused).
Budget: a Lambda zip of at most 15 MB compressed, which means a Lambda build without the embedded web client and
without the Azure SDK (9.3).

### 3.5 Verdict on Lambda for Kin

| Kin workload | Fits? | Notes |
|---|---|---|
| JMAP and GraphQL request/response | Yes | Event Function behind CloudFront and a function URL; 6 MB body limit means uploads go to S3 directly (9.2) |
| Blob downloads | Through redirects | Serve a 302 to a presigned S3 or signed CloudFront URL; streaming through Lambda drops to 2 MB/s after 6 MB **[V]** |
| SSE push | Only short | `closeafter=state` or a server cap of a few minutes; long streams cost $1.44 per user-month and a concurrency slot each (4.6) |
| Inbound mail | Not directly | Nothing in Lambda listens on TCP 25; SES or an edge hands Lambda the message (6) |
| Background jobs, retries, schedules | Yes | SQS event-source mappings and EventBridge Scheduler; 30 minutes per job is plenty |
| Long imports (IMAP, Takeout) | Yes | Chunked jobs; or durable functions; or a Managed Instance with 90-minute invocations |
| Realtime collaboration relay | Partly | Appends by POST work; fan-out needs a managed socket service (4.5) |
| SMTP submission, IMAP | No | No listener; needs the edge (8.6) |

---

## 4. Server-sent events

### 4.1 JMAP's event source (RFC 8620 §7.3)

The session's `eventSourceUrl` is a level-1 URI template that "MUST contain variables called `types`,
`closeafter`, and `ping`" **[V]** (`rfc/rfc8620.txt` lines 3969-4028; `jmap.md` 4.10):

- `types`: a comma-separated list of type names, or `*`.
- `closeafter=state`: "The server MUST end the HTTP response after pushing a state event. This can be used by
  clients in environments where buffering proxies prevent the pushed data from arriving immediately" **[V]**. The
  RFC's motive is buffering proxies, not short-lived compute; but the same parameter turns the stream into a long
  poll, which is exactly what request-scoped compute needs [I].
- `closeafter=no`: a normal persistent stream.
- `ping`: seconds between `ping` events when nothing else is sent; the server may clamp, but its minimum must
  not exceed 30 and its maximum must not be below 300 (`jmap.md` 4.10).
- Events are named `state` with a `StateChange` body. The server SHOULD give each an `id` that encodes the whole
  visible state, so a reconnect with `Last-Event-ID` gets every missed change at once. Pushes may be coalesced or
  lost; the client always recovers with `Foo/changes` (`jmap.md` 4.10, `client.md` 3.2).

Kin's rules [I]:

1. The event id is the account's modification sequence (`storage.md` decision 14: one modseq per account) plus
   a server epoch, so any instance in any mode can answer a `Last-Event-ID` without session state.
2. The server sends `ping` every 25 seconds by default: inside CloudFront's 30-second packet timer (4.4), the
   shortest default found on any path, and inside JMAP's 30-second bound.
3. Every stream has a server-side lifetime cap, `KIN_SSE_MAX_SECONDS`, set per mode below the platform's limit
   (Lambda: 300 s; box, cluster and Container Apps: 3,600 s). At the cap the server ends the response
   cleanly and the client reconnects at once with `Last-Event-ID`. This also bounds the cost of a stream whose
   client vanished, which Lambda would otherwise bill to the timeout (3.2).
4. A client that sees responses close right after opening, or pings never arriving, switches to
   `closeafter=state`. Electric's client does the same: it "falls back to long polling after 3 consecutive
   quick-close attempts, which suggests buffering" **[V]** (electric.ax/docs/api/http).

### 4.2 Connection limits under HTTP/1.1, HTTP/2 and HTTP/3

Over HTTP/1.1 a browser allows about six connections per host name, and each open event stream holds one, so
three or four tabs with a stream each can starve the page's own API calls [R]. The HTML Standard warns about this
per-server limit for `EventSource` [R]. HTTP/2 and HTTP/3 multiplex every stream over one connection, up to the
server's `SETTINGS_MAX_CONCURRENT_STREAMS` (commonly 100 or more) [R], so the problem disappears.

Kin avoids it twice: the web client runs one sync engine per browser profile in the leader tab and the other
tabs talk to it over `BroadcastChannel` (`client.md` decision 5), so a profile holds one push connection; and
every mode serves the API over HTTP/2 (CloudFront, ALB, Application Gateway and Container Apps ingress speak it;
in the box, Kin's own `hyper` listener does) [R; Container Apps **[V]**].

### 4.3 Sending an Authorization header

The browser's `EventSource` class cannot set request headers, only send cookies [R]. Kin's own web client now
signs in through a backend-for-frontend cookie (`__Host-kin_session`, `client.md` decision 12, `kith.md`
decision 9), so the cookie authenticates its event stream and its WebSocket; but third-party and native JMAP
clients send `Authorization: Bearer`, and the client reads the stream with `fetch` and a streaming body anyway, to
set `Last-Event-ID` and its CSRF header (`client.md` decision 6, 8.5). In Rust/WASM:

- `reqwest` 0.13.5 on `wasm32` exposes `Response::bytes_stream()` behind its `stream` feature, built on
  `wasm-streams` over the fetch `ReadableStream`, and keeps an abort guard alive with the stream, so dropping the
  stream aborts the request **[V]** (`agent-prior/raw/reqwest/wasm_response.rs`). `wasm-streams` 0.7.1
  (2026-11-08) and `gloo-net` 0.8.0 (2026-11-15) are current **[V]**.
- The event-stream parser is about a hundred lines and should be Kin's own: `eventsource-stream` 0.2.3 was last
  released in 2022 **[V]**.
- On reconnect the client sets `Last-Event-ID` itself; a missed ping (two intervals) means a dead connection;
  `navigator.onLine` is only a hint (`client.md` 3.2).

Managed socket services live on another host, where the host-only session cookie is never sent. AppSync Events
takes an API key, IAM, Cognito, OIDC or Lambda-authorizer credential in its WebSocket subprotocol header **[V]**;
since the browser holds no Kith token under the cookie design, Kin's API (cookie-authenticated) mints a
short-lived ticket for the edge, and channel names are capabilities, an HMAC of the subject and the access epoch
(`realtime.md` D12) [I]. API Gateway WebSocket would authorize `$connect` with a Lambda authorizer reading the same
ticket [R].

### 4.4 SSE through each provider's edge

| Edge | Passes SSE? | Buffering | Idle and duration limits | |
|---|---|---|---|---|
| CloudFront | Yes | Not cached if the behaviour disables caching | "Response timeout" applies to the first byte *and* "how long CloudFront waits after receiving a packet of a response from the origin and before receiving the next packet", default 30 s; a "response completion timeout" caps the whole response only if set; keep-alive to origin 5 s default **[V]** | `DownloadDistValuesOrigin.html` |
| API Gateway REST, `STREAM` mode | Yes; SSE is a named use case | No buffering in `STREAM` mode; no caching, no VTL, no content encoding | Up to 15 minutes; idle timeout 5 minutes (Regional, private) or 30 s (edge-optimized); first 10 MB unthrottled, then 2 MB/s **[V]** | `response-transfer-mode.html` |
| API Gateway HTTP API | No | Buffered | 30 s integration timeout [R] | |
| Lambda function URL, `RESPONSE_STREAM` | Yes | None | The function timeout (now up to 30 minutes); billed until the function returns even if the client left; first 6 MB uncapped, then 2 MB/s **[V]** | `config-rs-invoke-furls.html`, `streaming` page |
| Lambda Web Functions | Yes, native | None | `timeoutSeconds` up to 900 s bounds the stream; at the limit the client gets "a truncated body and no `lambda-web-error-type` header" **[V]** | Web Functions configuration page |
| Application Load Balancer (to instances or containers) | Yes | None | Idle timeout default 60 s, 1 to 4,000 s; HTTP/2 PING frames do not reset it **[V]**. Lambda targets are buffered (no streaming, about 1 MB) [R] | `aws-alb-attrs.md` (realtime scratch) |
| Network Load Balancer | Yes (TCP pass-through; Kin terminates TLS) | None | TCP idle default 350 s, 60 to 6,000 s; TLS listeners fixed at 350 s **[V]** | `aws-nlb-idle.md` |
| Azure Front Door | **No.** "Front Door doesn't support Server-Sent Events (SSE)" **[V]** | | WebSocket: 5-minute idle, at most 2 hours; origin response timeout up to 240 s **[V]** | `afd-websocket.md`, `afd-troubleshoot.md` |
| Azure Application Gateway v2 | Yes, with response buffering turned off | Response buffer on by default; must be disabled **[V]** | Backend request timeout must exceed the gap between events (1 to 86,400 s, default 20 s); front-end TCP idle 4 min default; HTTP/2 front-end idle 180 s fixed **[V]** | `agw-sse.md`, `agw-http-settings.md`, `agw-faq.md` |
| Azure Container Apps ingress | Yes (HTTP/1.1, HTTP/2, WebSocket, gRPC) | Not documented | "Request time out is 240 seconds" on the ingress page; the environment's ingress settings call it an *idle* request timeout, 4 minutes by default, 4 to 30 configurable **[V]**, so a stream that pings every 25 s should not be cut [I] | `aca-ingress-overview.md` |
| Azure Functions (Flex) | Custom handlers stream with `enableProxyingHttpRequest` **[V]** | | "230 seconds is the maximum amount of time that an HTTP triggered function can take to respond" **[V]**; streams longer than that unverified | `fn-scale.md`, `fn-custom-handlers.md` |
| DigitalOcean load balancer | Yes | None | HTTP idle 60 s default, 30 to 600 s; WebSockets get a one-hour inactivity timeout **[V]** | `do-lb-manage.md`, `do-lb-features.md` |
| DigitalOcean App Platform | Unknown | Traffic passes through Cloudflare's CDN (`cloud.md` 2.2) **[V]** | Not documented; a 2023 community question reports an SSE endpoint stuck "pending" on App Platform while working on a Droplet **[V]**, answers not readable | |
| Cloudflare proxy | Yes | Streams `text/event-stream` [R] | Proxy Read Timeout 125 s (configurable only on Enterprise, up to 6,000 s), Proxy Idle Timeout 900 s **[V]** (`cf-connection-limits.md`, `cf-error-524.md`) | |
| Google Cloud Run | Yes | None | Request timeout default 5 min, at most 60 min; "WebSockets streams are HTTP requests" subject to it **[V]** | `run/docs/configuring/request-timeout` |

Rule for Kin [I]: send `Cache-Control: no-cache`, `Content-Type: text/event-stream`, no compression on the
stream, a ping every 25 s, and end the response at the mode's cap. With that, every edge above except Front Door
carries Kin's stream. On Azure, do not route the push endpoint through Front Door; route it to Application
Gateway or Container Apps directly, or push over WebSocket (Front Door supports WebSocket **[V]**).

### 4.5 Which channel for which traffic

| Traffic | Box and cluster | Serverless (AWS) | Why |
|---|---|---|---|
| Mail, calendar, contacts, tasks state changes (`StateChange`: tiny, coalescable, may be lost) | JMAP over WebSocket (RFC 8887) on the session cookie when the session advertises it, and the JMAP event source read with `fetch` as the baseline and fallback (`client.md` decision 6, `realtime.md` D8) | AppSync Events channel per account (or API Gateway WebSocket); `closeafter=state` SSE through the function URL for standard JMAP clients | The client always reconciles with `/changes`, so the channel only needs to be fast, not reliable (`inspiration.md` 5.4, `e2ee.md` D25: ids and state strings only) |
| New-mail notification while no tab is open | Web Push (RFC 8030, encrypted per RFC 8291, VAPID per RFC 8292 and RFC 9749) | Same | Nothing else reaches a closed app. Must be user-visible in Chrome and Edge (4.7) |
| Realtime document updates (sealed CRDT records) | HTTP binding first, `POST /collab/v1/{doc}/records` up and SSE down; the WebSocket binding second (`collab.md` D18, revised) | POST to Lambda (Postgres or DSQL assigns order) + the managed socket for fan-out; sealed records up to AppSync's 240 KB message limit ride the message **[V]**, larger ones are fetched by id | Order and durability come from the database, never the socket (`collab.md` 4.3.10) |
| Presence and cursors (ephemeral, high rate) | WebSocket; in-process fan-out | Managed socket, rate-limited to about one update per second per user and coalesced [I] | Never through the database; lossy is fine. `collab.md` accepts "presence degrades to a lower rate there; editing does not" |
| A standard JMAP client (Thunderbird, aerc and so on) | Event source | `closeafter=state` long poll; or no push and the client polls | Standard clients do not know Kin's managed-socket capability |

POST up and SSE down is an established pattern. **Braid-HTTP** (`draft-toomim-httpbis-braid-http-05`, 2 Nov 2026,
now split into companion drafts on subscriptions, poll-and-push modes, replayable updates, multiresponses,
versions and merge types, all individual drafts) adds subscriptions and versioned updates to HTTP **[V]**
(IETF datatracker). **Electric** syncs Postgres "shapes" over plain HTTP: the client requests with `live=true`, an
`offset` and a shape `handle`, and the server holds the request until data arrives (long poll), or with
`live_sse=true` keeps an SSE stream with keep-alive comments every 21 s; responses carry `cache-control` and
`etag` so a CDN can collapse many identical live requests into one origin request; writes go through the
application's own API **[V]**. Kin's relay HTTP binding (`collab.md` 4.3.10) is the same shape: appends by POST,
`read since` by GET with an offset, subscribe by SSE.

### 4.6 What it costs to hold a connection open

Assumption [A]: one push connection per active user, 8 hours a day for 30 days (240 h, 14,400 minutes, 864,000
s per user-month), 3,000 state changes pushed per user-month. Script: `scratch-hosting/calc/costs.py`.

| Where the connection is held | Arithmetic | Per user-month | 1,000 users |
|---|---|---|---|
| Lambda Event Function holding SSE, 128 MB, Arm | 864,000 s × 0.125 GB = 108,000 GB-s × $0.0000133334 | **$1.44** (+ $0.0001 for 480 reconnect requests) | **$1,440**, and up to 1,000 concurrent executions, the whole default account quota **[V]** prices |
| Lambda Web Functions (Node.js only) | One environment holds 64 streams by default; memory 0.5 GB × 864,000 s × $0.0000036667 = $1.58 per environment for those 8 h; CPU for pings negligible | $0.025 at 64 users per environment | about $25 [I] |
| Azure Functions Flex, 512 MB instance | Billed for instance memory while executing: 0.5 × 864,000 × $0.000026 = $11.23 per instance, shared by its concurrent streams; 100,000 GB-s free | depends on streams per instance; at 100, $0.11 | about $112 [I]; streams beyond 230 s unverified |
| Azure Container Apps, 0.25 vCPU and 0.5 GiB replica | Active rate while any request is open: 864,000 × (0.25 × $0.000024 + 0.5 × $0.000003) = $6.48 per replica, shared by thousands of streams; free grant 180,000 vCPU-s and 360,000 GiB-s | under $0.01 | about $6.50 for one replica [I] |
| Google Cloud Run, request-based, 1 vCPU and 0.5 GiB | 864,000 × ($0.000024 + 0.5 × $0.0000025) = $21.82 per instance, up to 1,000 concurrent requests | $0.02 at 1,000 per instance | about $22 [I] |
| Cloudflare | A Worker bills CPU time, not duration **[V]**, but fan-in needs a Durable Object: $12.50 per million GB-s at 128 MB while active; WebSockets that hibernate cost no duration **[V]** | $1.35 for a Durable Object kept awake 8 h by SSE; about $0 with hibernating WebSockets | |
| **API Gateway WebSocket** | 14,400 min × $0.25/M = $0.0036; messages: 3,000 pushes + 1,600 client keep-alives (one per 9 minutes, inside the 10-minute idle timeout) × $1/M = $0.0046 | **$0.0082** | **$8.20** **[V]** prices |
| **AppSync Events** | 14,400 min × $0.08/M = $0.0012; 3,000 deliveries × $1/M = $0.003 (the service's own keep-alive every 60 s; whether it is billed is not stated) | **$0.0042** | **$4.20** **[V]** prices |
| IoT Core (MQTT over WebSocket) | $0.08/M connection-minutes + $1.00/M messages | about $0.004 | about $4 **[V]** prices; device-style auth model |
| Azure Web PubSub, Standard | $1.61 per unit-day (1,000 concurrent connections, 1,000,000 message units of 2 KB per unit-day included) = $48.30 per 30-day month per unit **[V]** | $0.048 at 1,000 users per unit | $48.30 |
| Box VM | Measured: an `axum` SSE server held 12,000 idle streams in about 380 MB, 32 KB each, falling to about 5 KB each after a paced burst **[M]** (`scratch-realtime/wsbench/results_sse.txt`) | $0 marginal | 1,000 streams in 5 to 34 MB on the $12 VM |

Reading. Holding a stream in an Event Function is affordable for one to three users (the free 400,000 GB-s
covers about 3.7 users at these hours) and absurd beyond that. Web Functions would fix the price (active-CPU
billing and 64 to 128 streams per environment) but not for Rust. The managed socket services cost well under a
cent per user. On a VM the connection is free.

**Decision for serverless push**: AppSync Events, because it fans out by channel (publish once to a channel,
every subscriber receives it), accepts a Lambda authorizer for Kin's own tickets, costs a third of API Gateway's price per connection-minute, and keeps a connection for up to 24
hours with 200 subscriptions per connection **[V]**. Strongest alternative: API Gateway WebSocket, which
can carry JMAP over WebSocket (RFC 8887) frames to a Lambda function. It loses because fan-out needs Kin to keep a
connection registry and POST to every connection id, its connections end after 2 hours and idle out after 10
minutes **[V]**, and the AWS Emulator cannot test the `@connections` path end to end today (its tracked issue
`apigatewaymanagementapi-is-untestable-end-to-end-the-websocket`) **[V]**. `realtime.md` reaches the same choice
(its D10). Confidence: medium.

### 4.7 Where Web Push alone is enough

Web Push needs no open connection: the browser vendor's push service holds it, at no charge to the sender [R].
Kin pays only for the function invocation that sends each push. JMAP already defines the subscription object
(RFC 8620 §7.2, with VAPID per RFC 9749; checklist in `jmap.md` 4.10).

Constraint: Chrome and Edge "will reject the Promise if `userVisibleOnly` is not set to `true`" **[V]** (MDN,
`PushManager.subscribe`); Safari also requires visible notifications [R], and on iOS Web Push works only inside
Home Screen web apps whose manifest has a non-default `display` (`offline.md`, from browser-compat data) **[V]**.
Every push to a browser must show a notification. So Web Push alone is enough for:

- new-mail notifications when no Kin tab is open (whether to notify is decided at ingest, the one moment the
  server sees the message anyway, and kept as a readable verdict keyword, which `e2ee.md` D4 allows),
- calendar reminders (`e2ee.md` D22 already chose "jittered alarm tokens for web push"),
- invitations, mentions and share notices,
- the sealed-mode summary: the payload (about 4 KB at most [R]) is encrypted to the browser by RFC 8291, and the
  service worker can decrypt a sealed summary with keys it already holds, so "Anna: Lunch?" can appear without the
  server reading it [I].

It is not enough for keeping an open app current (each push would pop a notification), for collaboration, or for
presence. With the app open, use the event stream or the managed socket; when the app opens, `/changes` catches
up. In serverless mode Web Push is cheap and fully event-driven, so it should be the default notification path
there and in every other mode.

---

## 5. Serverless building blocks on each target

Prices in `cloud.md` section 3 (VMs, managed Postgres, buckets, load balancers) are not repeated here.

### 5.1 AWS

| Service | Kin uses it for | Limits that matter | Price (us-east-1) | |
|---|---|---|---|---|
| Lambda Event Functions | HTTP API, ingest, jobs, push publisher | 3.2 | 3.2 | **[V]** |
| Function URLs | The HTTP entry, behind CloudFront | Public internet only ("function URLs do not" support PrivateLink); `AWS_IAM` or `NONE` auth; buffered 6 MB or streamed 200 MB; a durable function needs an execution timeout of at most 1,800 s to get one **[V]** | No charge beyond Lambda [R] | |
| API Gateway | WebSocket alternative; REST streaming if a WAF-style API front is wanted | REST: streaming up to 15 min, 5-minute idle (Regional). HTTP API: no streaming. WebSocket: 500 new connections/s per account, 2-hour connections, 10-minute idle, 128 KB messages in 32 KB frames, 29 s integration timeout **[V]** | REST $3.50 per million; HTTP $1.00 per million; WebSocket $1.00 per million messages and $0.25 per million connection-minutes **[V]** (price-list file, 2026-11-12) | |
| AppSync Events | Push fan-out (4.6) | Auth: API key, IAM, Cognito, OIDC, Lambda; 240 KB per delivered message; 1.2 MB per publish, 5 events per batch; 2,000 connects/s; 10,000 inbound events/s; 25 publishes/s per connection; 24-hour connections; keep-alive every 60 s **[V]** | $1.00 per million operations, $0.08 per million connection-minutes **[V]** | |
| SES | Inbound and outbound mail | Section 6 | Section 6 | |
| S3 | Sealed blobs, raw inbound drop, web assets, backups | Conditional writes: `If-None-Match` (Aug 2024), `If-Match` (25 Nov 2024), conditional deletes (16 Sep 2025), conditional copy (29 Oct 2025) **[V]**; event notifications to Lambda, SQS, SNS, EventBridge [R]; S3 Files, a file-system view of a bucket (7 Apr 2026) **[V]** | $0.023 per GB-month; $0.005 per 1,000 PUTs; $0.0004 per 1,000 GETs **[V]** (`cloud.md`) | |
| SQS | Job queue, ingest queue, dead-letter queues | Delay at most 15 minutes [R]; visibility timeout at least 6 × the function timeout for an event-source mapping **[V]** | Standard $0.40 per million, FIFO $0.50 per million **[V]** | |
| SNS | SES feedback (bounces, complaints) | | $0.50 per million publishes; deliveries to Lambda and SQS free **[V]** | |
| EventBridge, Scheduler | Timers: retries beyond 15 minutes, daily reports, expiry sweeps | One-time `at()` schedules and cron schedules [R] | Scheduler: first 14 million invocations free each month, then $1.00 per million; custom events $1.00 per million **[V]** | |
| Step Functions | Not needed | Durable functions are the in-Lambda alternative **[V]** | $0.025 per 1,000 state transitions (Standard) [R] | |
| DynamoDB | Optional connection registry for API Gateway WebSocket; not the system of record (7) | 400 KB items; transactions of up to 100 items [R] | On demand: $0.625 per million write units, $0.125 per million read units, $0.25 per GB-month; Streams reads $0.20 per million **[V]** | |
| Aurora PostgreSQL Serverless v2 | System of record in serverless mode, option 1 | Auto-pause at 0 ACU after 300 to 86,400 s without user connections; resume "approximately 15 seconds", 30 s or more after 24 hours paused; a connection attempt without valid credentials still resumes it; an attached RDS Proxy prevents pausing; the Data API resumes the writer **[V]**. Express configuration (25 Mar 2026): no VPC, an internet access gateway for the PostgreSQL wire protocol, IAM authentication only, default parameter group at creation, AWS-owned encryption key, no RDS Proxy without a VPC **[V]** | $0.12 per ACU-hour (about 2 GiB per ACU), storage $0.10 per GB-month, I/O $0.20 per million, Data API $0.35 per million requests **[V]**; free plan: up to 4 ACU and 1 GiB per cluster **[V]** | |
| Aurora DSQL | System of record in serverless mode, option 2 | 7.2 | $8.00 per million DPU; $0.33 per GB-month; first 100,000 DPU and 1 GB free each month **[V]** | |
| RDS Proxy | Avoid | Prevents auto-pause **[V]** | Per ACU-hour of the database for Aurora Serverless **[V]** | |
| Secrets Manager, Parameter Store, KMS | DKIM private keys, VAPID key, key-encryption keys | | Secrets Manager $0.40 per secret-month; Parameter Store standard free; KMS $1 per key-month and $0.03 per 10,000 requests **[V]** (`cloud.md`) | |
| CloudFront | One distribution for the web client (S3, with origin access control) and the API (function URL with `NONE` auth, reachable only with a secret header CloudFront adds); WebSocket pass-through. Origin access control for a function URL would replace the client's `Authorization` header with CloudFront's signature and requires every `POST` and `PUT` to carry `x-amz-content-sha256`, because "Lambda doesn't support unsigned payloads" **[V]**, which standard JMAP clients will not send | Packet timeout 30 s by default (4.4) **[V]**. Flat-rate plans with no overage charges: Free $0 (1 million requests, 100 GB), Pro $15 (10 million, 50 TB), Business $200 (125 million, 50 TB), Premium from $1,000; "Free Tier accounts cannot use" them **[V]** | Pay-as-you-go otherwise | |
| ACM, Route 53 | Certificates for CloudFront; the provider's zone | | ACM public certificates free [R]; Route 53 $0.50 per zone **[V]** (`cloud.md`) | |

Gone or closing: App Runner (no new customers since 30 Apr 2026) and WorkMail (end of support 31 Mar 2027)
**[V]**; ECS Express Mode is HTTPS-only (`cloud.md` 2.2) **[V]**.

### 5.2 Azure

| Service | Fit for Kin | Limits that matter | Price (eastus) | |
|---|---|---|---|---|
| Functions, Flex Consumption | Weak | Linux; scales to zero; instance memory 512, 2,048 or 4,096 MB; Rust only as a *custom handler* ("lightweight web servers that receive events from the Azure Functions host"; HTTP response streaming with `enableProxyingHttpRequest`); "Azure Functions isn't a standard reverse proxy"; HTTP triggers must respond within 230 s; host start times out after 30 s; one app per plan; 1,000 instances at most; minimum billed execution 1,000 ms **[V]** | On demand $0.000026 per GB-s after 100,000 GB-s free; $0.40 per million executions after 250,000 free; always-ready baseline $0.000004 per GB-s **[V]** (retail price API) | |
| Container Apps, consumption | **Good: runs the box image unchanged** | Scale to zero by HTTP, TCP or KEDA rules; HTTP ingress with HTTP/2, WebSocket and gRPC; "request time out is 240 seconds", and the environment's ingress settings make the *idle* request timeout 4 minutes by default, configurable up to 30 **[V]**; external TCP ingress (port 25 included) only in an environment with a virtual network; up to 290 external TCP ports per environment; "Express" environments are HTTP-only and a bug report measured about 500 ms added to every request (issue 1856, closed 18 Nov 2026) **[V]**; outbound port 25 "unsupported" for PaaS (`cloud.md`) **[V]** | Active $0.000024 per vCPU-s and $0.000003 per GiB-s; idle (at the minimum replica count, not serving HTTP, under 0.01 vCPU and 1,000 B/s) $0.000003 for both; $0.40 per million requests; free each month 180,000 vCPU-s, 360,000 GiB-s, 2 million requests **[V]** | |
| Web PubSub | Push fan-out on Azure | 1,000 concurrent connections per unit; units of 1, 2, 5 ... 100; WebSocket, Socket.IO, MQTT; event handlers upstream to HTTP **[V]** | Standard $1.61 per unit-day with 1 million 2 KB messages per unit-day included, then $1.00 per million; Premium $2.00 per unit-day; a free tier [R: 20 connections] **[V]** prices | |
| Service Bus, Event Grid, Queue Storage | Job queues and blob events | | Service Bus Basic $0.05 per million operations; Standard about $10 a month plus $0.80 to $0.20 per million; Event Grid $0.60 per million event operations; Queue Storage v2 $0.004 per 10,000 operations **[V]** | |
| Blob Storage | Sealed blobs | Not the S3 API (`cloud.md` 3.4); conditional headers (`If-None-Match: *`) supported; user-delegation SAS for direct uploads **[V]** (saved docs) | Hot LRS $0.0208 per GB-month, writes $0.05 and reads $0.004 per 10,000 **[V]** | |
| PostgreSQL Flexible Server | The only Postgres to use | No automatic pause; stop and start by hand [R: a stopped server restarts after seven days] | Burstable B1ms $12.41 plus $0.115 per GiB (`cloud.md`) **[V]** | |
| HorizonDB | Not yet | Public preview (Build 2026); scale-to-zero not offered in the pages read **[V]** | $0.18266 per vCore-hour, storage $0.25 per GB-month **[V]** | |
| Neon on Azure | **Gone** | Azure regions deprecated 7 Apr 2026, no new projects; no platform updates after 5 Oct 2026; Neon points Azure users at Databricks Lakebase **[V]** | | |
| Cosmos DB serverless (NoSQL) | Only with a non-SQL store (7) | Single region; 5,000 RU/s per physical partition **[V]** | $0.25 per million RU **[V]** | |
| Cosmos DB for PostgreSQL | No | "on a retirement path and no longer recommended for new projects" **[V]** | | |
| Communication Services Email | **Not for new work** | Outbound only: "Azure Communication Service only supports outbound emails" **[V]**. All of ACS announced for retirement on 23 Sep 2026, effective 30 Sep 2028; Microsoft points to Microsoft 365 High Volume Email, Exchange Online, Infobip and Telesign **[V]** | $0.00025 per message and $0.00012 per MB (`cloud.md`) **[V]** | |
| Front Door | Not in front of the push endpoint | No SSE (4.4) **[V]** | Standard base fee $35 a month [V price list, one zone] | |

There is **no inbound mail service on Azure**. A Microsoft Q&A answer of 10 Mar 2026 confirms that ACS "currently
supports only outbound email" and finds no other Azure-native inbound service **[V]**. Mail must reach a
listener Kin runs: a VM or Container Apps with TCP ingress.

### 5.3 DigitalOcean

| Service | Fit for Kin | Limits | Price | |
|---|---|---|---|---|
| Functions | No | Go, Node.js, PHP, Python only; 15 minutes including init; parameters and results at most 1 MB; 128 MB to 1 GB; 120 concurrent invocations per namespace; built function at most 48 MB **[V]** | $0.0000185 per GiB-second after 90,000 free **[V]** | |
| App Platform | HTTP side only, and not for SSE until tested | "You cannot open SMTP ports on App Platform containers"; amd64 images; traffic through Cloudflare's CDN (`cloud.md` 2.2) **[V]**; uploads time out after 600 s **[V]**; Scale to Zero is a private preview, billing a sleeping component at 10% of its price, after 10 minutes to 24 hours of inactivity **[V]** | From $5 a month for 1 shared vCPU and 512 MiB (`cloud.md`) | |
| Managed PostgreSQL | Cluster mode | Never pauses; standby nodes only on Advanced Edition for new clusters after 30 Nov 2026 (`cloud.md`) **[V]** | From $15.15 | |
| Spaces | Blobs | S3-compatible, partial (`cloud.md` 3.1) | $5 for 250 GiB and 1 TiB out | |
| MicroVMs (new) | No | Pause when idle and resume on the next request with memory intact; reachable only through HTTPS URLs that require a token in the `Authorization` header ("a browser that opens a URL directly gets HTTP 401"); no public IP, no IPv6; one region (MKC1) **[V]** | $0.022 per vCPU-hour and $0.0085 per GiB-hour while running; $0.05 per GiB-month of storage **[V]** | |

Nothing on DigitalOcean scales Kin to zero, and nothing but a Droplet (or a Kubernetes node) accepts mail;
Droplets cannot send on 25, 465 or 587 (`cloud.md` 2.1).

### 5.4 For comparison: Cloudflare, Fly.io, Google Cloud Run

| | Cloudflare | Fly.io | Google Cloud Run |
|---|---|---|---|
| Compute for Kin | Workers in Rust compiled to WASM (`worker` crate 0.9.0, 2026-11-11, Apache-2.0) **[V]**: no Tokio, no `sqlx`, 128 MB per isolate, CPU limit 30 s by default and 5 min at most per request **[V]**; a second implementation of every adapter. Containers (Workers Paid; instance types from 1/16 vCPU and 256 MiB) run the image **[V]** | Machines run the image; scale to zero with `auto_stop_machines` and `auto_start_machines`, also on raw TCP services; "a cold start takes about 2 seconds or more", faster from `suspend` **[V]** | Runs the image; scale to zero; timeout 5 min default, 60 min at most **[V]** |
| Long connections | WebSocket on Durable Objects with hibernation (4.6) | Proxy holds WebSocket and SSE [R] | Streams are requests, capped by the timeout **[V]** |
| Inbound mail | **Email Routing**: inbound "Unlimited" on free and paid plans, processed by an Email Worker; the domain's DNS must be on Cloudflare [R for the DNS requirement] **[V]** pricing. Raw TCP to a Worker through Spectrum is a public beta, one app per zone on Pro and Business **[V]** | Yes: "inbound email is completely OK with a regular TCP `[[services]]` block" (staff, June 2026); no customer PTR, so outbound must relay (`cloud.md`) **[V]** | No (HTTP only; Google Cloud blocks outbound 25, `mail.md` 9) |
| Outbound mail | Email Sending (beta, Workers Paid): 3,000 included a month, then $0.35 per 1,000; 25 MiB per message **[V]** | Relay | Relay |
| Data | D1 (SQLite): storage $0.75 per GB-month beyond 5 GB; R2: $0.015 per GB-month, free egress, $4.50 per million writes; Queues $0.40 per million operations; Hyperdrive pools connections to an external Postgres **[V]** | Managed Postgres from $38 a month **[V]** | Cloud SQL (not reviewed) |
| Price floor | Workers Paid $5 a month (10 million requests and 30 million CPU-ms included; $0.30 per million requests, $0.02 per million CPU-ms; no duration charge) **[V]** | 256 MB Machine $2.19 a month running; stopped Machines bill only their root filesystem at $0.15 per GB; dedicated IPv4 $2 **[V]** | $0.000024 per vCPU-s, $0.0000025 per GiB-s and $0.40 per million requests (request-based billing); free 180,000 vCPU-s and 360,000 GiB-s **[V]** |
| Verdict | Attractive for an edge-native product; for Kin it would be a third runtime target with its own storage model. Not now | The cheapest scale-to-zero SMTP edge if a non-target provider is acceptable (8.6) | No advantage over Container Apps or a VM for Kin |

---

## 6. Receiving and sending mail without a server

### 6.1 The AWS pipeline

```
 sending MTA
     |  SMTP, STARTTLS (receipt rule TlsPolicy=Require bounces cleartext)
     v
 inbound-smtp.<region>.amazonaws.com   (customer's MX; 22 Regions)
     |  1 IP filters: SES block list incl. Spamhaus, Kin's allow/deny lists   -> refused in session, not billed
     |  2 recipient match: a rule's recipients, or a catch-all rule for every verified domain
     |  3 SPF, DKIM, DMARC; spam and virus scan if ScanEnabled
     |  4 250 to the sender  <-- the sender is answered here, before any Kin code runs
     v
 receipt rule actions, in order (at most 10):
     a. S3: s3://kin-inbound-raw/<prefix>/<SES message id>   (<= 40 MB incl. headers; SSE-KMS bucket key;
        unversioned; lifecycle deletes after 1 day)
     b. S3 event -> SQS kin-ingest (DLQ after 5 receives) -> Lambda kin-ingest, batch 10
        (or a Lambda action, InvocationType=Event)
     v
 kin-ingest (Rust, arm64; idempotency key = SES message id)
     1 read the notification (receipt.recipients = envelope RCPT TO; verdicts; timestamp) and the raw object
     2 re-evaluate: SPF and DKIM with mail-auth against the client address in SES's Received header;
       DMARC by the RFC 9989 tree walk; ARC for diagnostics (mail.md D4, D6)
     3 policy engine, optional Rspamd over HTTP (mail.md D14), per-tenant ingest rules (Sieve subset)
     4 resolve recipients -> accounts; unknown -> drop and log (never bounce: the sender may be forged)
     5 seal raw, parsed document and summary under a fresh content key; HPKE-seal that key to the account's
       epoch inbound key (e2ee.md D3, D7); remote-content tickets for R4 (e2ee.md D23)
     6 write sealed objects to s3://kin-blobs/v1/<tenant>/<oo>/<object id> (`storage.md` decision 9)
     7 one transaction: delivery record, index rows, change-log entry (`storage.md` decisions 10, 14)
     8 publish a change hint (account, modseq) to the push adapter; Web Push if the user wants a notification
     9 delete the raw object (and the SQS message)
```

Why an SQS queue between S3 and the function rather than the receipt rule's own Lambda action: retries with
backoff, a dead-letter queue, batching, and an ingest that keeps working when the database is paused or failing
(messages wait in SQS for up to 14 days [R]). The rule's Lambda action is asynchronous anyway; AWS recommends
`Event` "unless synchronous is absolutely necessary", and a synchronous call has a 30-second limit **[V]**.

### 6.2 Limits and latency

| Limit | Value | |
|---|---|---|
| Regions with receiving | 22: us-east-1, us-east-2, us-west-1, us-west-2, af-south-1, ap-southeast-3, ap-south-1, ap-northeast-3, ap-northeast-2, ap-southeast-1, ap-southeast-2, ap-northeast-1, ca-central-1, eu-central-1, eu-west-1, eu-west-2, eu-south-1, eu-west-3, eu-north-1, il-central-1, me-south-1, sa-east-1. Not GovCloud **[V]** | AWS General Reference, SES endpoints |
| Message size | 40 MB including headers to S3; 150 KB through the SNS action; headers 10 KB (SNS) or 50 KB (Lambda event) **[V]** | SES quotas |
| Rules | 200 rules per rule set, 10 actions per rule, 500 recipients per rule, 40 rule sets per account, one active at a time, 100 IP filters, none adjustable **[V]** | SES quotas, concepts |
| Identities | 10,000 per Region (adjustable); receiving needs a verified domain identity **[V]** | |
| The Lambda event | Metadata and headers, never the body ("it doesn't contain the body of the message") **[V]** | |
| Encryption | Bucket default SSE-KMS is enough. The rule's own "message encryption" is client-side encryption that the AWS SDK for Java and Ruby decrypt **[V]**; the Rust SDK has no S3 encryption client [R], so Kin would have to implement that format. Do not use it | |
| Object Lock | "SES does not support receipt rules that upload to S3 buckets enabled with object lock configured with a default retention period" **[V]** | |
| Latency | Not documented. Expect seconds from the sender's DATA to the S3 object, plus SQS and Lambda (about 0.1 to 1 s warm, plus 15 to 30 s if Aurora is paused) [I] | |

### 6.3 Cost per 1,000 inbound messages

Assumption [A]: average 60 KB; 5% above 256 KB with four 256 KB chunks on average.

| Item | Arithmetic | Cost |
|---|---|---|
| SES receiving | 1,000 × $0.10/1,000 | $0.100 |
| SES chunks | 50 messages × 4 chunks × $0.09/1,000 | $0.018 |
| S3 | 1,000 PUTs by SES + 1,000 GETs + 1,000 sealed PUTs: 2 × $0.005 + $0.0004 | $0.010 |
| SQS | about 3 requests per message: 3,000 × $0.40/M | $0.001 |
| Lambda ingest, 1 GB, 300 ms | 300 GB-s × $0.0000133334 + 1,000 × $0.20/M | $0.004 |
| KMS with S3 Bucket Keys | negligible [R] | ~$0 |
| **Total** | | **about $0.13 per 1,000 messages**, almost all of it SES |

Mail Manager instead of receipt rules: $0.15 per 1,000 messages for processing plus $50 per open ingress
endpoint per month on à-la-carte pricing (the Enterprise plan includes one endpoint) **[V]**.

### 6.4 What SES checks, and what Kin must still do

| Check | SES | Kin | |
|---|---|---|---|
| Blocked IPs | SES list plus Spamhaus, at connection time; "there are no logs that show which IP addresses are being blocked" **[V]** | Its own DNSBL policy only after acceptance; other block lists (`mail.md` 8.3) are unavailable in session | |
| Recipient validation | Accepts any address of a domain that a rule matches; a catch-all rule accepts every address of every verified domain **[V]** | Drop unknown recipients silently. In-session refusal needs explicit address lists: 500 per rule × 200 rules, or Mail Manager address lists (100 lists of 100,000) evaluated "during the SMTP RCPT TO command" **[V]** | |
| SPF, DKIM, DMARC | Verdicts PASS, FAIL, GRAY, PROCESSING_FAILED; `dmarcPolicy` when DMARC fails; an `Authentication-Results` header on the stored message **[V]** | Re-evaluate with `mail-auth` for RFC 9989 semantics, which SES's DMARC result may not follow [I]; act on the results (SES "doesn't take any actions on received email" **[V]**) | |
| ARC, reverse DNS, HELO policy, rate per client, greylisting | Not offered | ARC verification for diagnostics; the rest is impossible in this mode | |
| Spam and viruses | Optional scan, coarse verdicts (`X-SES-Spam-Verdict`, `X-SES-Virus-Verdict`) **[V]** | Kin's classifier and optional Rspamd decide junk or quarantine | |
| TLS | `TlsPolicy` `Require` bounces cleartext, default `Optional` **[V]** | Record TLS facts from the `Received` header for the UI | |
| Size | 40 MB hard limit | Per-tenant limit after the fact (drop, never bounce) | |
| Refusal in session | Only for IP filters and unmatched recipients | `mail.md` D11 (decide before the final 250, no accept-then-bounce) and `e2ee.md` D3 (seal, then answer 250) **cannot hold**. The mode must drop or quarantine, never bounce | |

### 6.5 Customer domains

1. **MX.** The customer publishes `MX 10 inbound-smtp.us-east-1.amazonaws.com` (or the Mail Manager endpoint's
   own host name) **[V]**. The provider cannot hide this behind its own name: an MX target must not be a CNAME
   (RFC 2181 §10.3) [R], and SES's addresses are not Kin's to publish as A records. Switching that domain to an
   edge or a box later means asking every customer to change MX again, which defeats `mail.md` D16 ("so that
   keys and policies rotate without the customer touching DNS again"). This lock-in is the strongest argument
   for the edge (6.8).
2. **Verification and DKIM.** Each customer domain becomes an SES identity in the receiving and sending Region.
   With BYODKIM Kin generates the key pair, publishes the public key in the provider's zone behind the selector
   CNAMEs that `mail.md` D16 already asks customers to add, and hands SES the private key; the same DNS then
   verifies the identity and signs, in every mode [I]. Easy DKIM needs three CNAMEs pointing at SES's zone
   instead (`dns` draft) **[V]**.
3. **MAIL FROM.** For SPF alignment SES needs a custom MAIL FROM subdomain with an MX to
   `feedback-smtp.<region>.amazonses.com` and an SPF TXT (`cloud.md` 2.5). The customer can delegate it with one
   CNAME (`bounce.example.com CNAME t123.bounce.provider.example`) because the MX *owner* may be an alias; only
   the MX *target* may not [R].
4. **Rules at scale.** One active rule set with a catch-all rule covers every verified domain and scales to the
   identity quota (10,000 per Region, adjustable). Kin creates identities at runtime through the SES API when a
   customer adds a domain; Terraform creates only the rule set, the buckets and the queue [I]. Tenants of a
   large provider would need Mail Manager: recipient checks against address lists at `RCPT TO`, per-endpoint
   traffic policies, a TLS policy of `REQUIRED`, `OPTIONAL` or `FIPS` (US and Canada only), STARTTLS only ("Implicit
   TLS ... is not supported"), at most 10 open ingress endpoints per Region **[V]**.
5. **Reputation.** SES has a tenant feature for separating senders' reputations: 10,000 tenants per account
   **[V]**, priced $0.005 per tenant-month plus $0.005 per 1,000 messages à la carte **[V]**.

### 6.6 Privacy position

Any MX sees a message in plaintext unless the sender encrypted it end to end; that is true of Kin's own SMTP
listener too (`e2ee.md` lists "inbound external mail at the moment of delivery" among the plaintext moments). With
SES the plaintext additionally:

- is accepted, scanned and stored by a third party before Kin decides anything;
- sits in an S3 object for seconds to minutes, and up to the lifecycle limit if ingest is failing;
- is readable by any principal with access to that bucket and key (Kin's ingest role, the account's
  administrators), and its metadata reaches CloudWatch and CloudTrail data events if enabled.

The mitigations are the bucket design of 6.1 (unversioned, so a delete really deletes; 1-day lifecycle;
SSE-KMS with a dedicated key; a bucket policy that only SES may write and only the ingest role may read), and
the honest statement in the admin console that SES is a processor of all inbound mail. Operators who will not
accept that use the edge (6.8). Outbound has the same property in every relay mode (`cloud.md` 2.5).

### 6.7 Outbound through the SES API

| Topic | Fact or rule | |
|---|---|---|
| API | SES v2 `SendEmail` with raw content; 40 MB per message after encoding; 50 recipients per message; throttling as low as 40 MB/s **[V]** | SES quotas |
| Sandbox | New accounts: 200 messages per 24 hours, 1 per second, verified recipients only, per Region, until production access is granted **[V]** | |
| Price | $0.10 per 1,000 recipients plus $0.12 per GB of attachments; dedicated IPs $24.95 a month each; managed dedicated IPs $15 a month plus $0.08 per 1,000 **[V]** | SES pricing page saved today |
| DKIM | Kin signs with the tenant's key before handing over (`cloud.md` 2.5). SES also adds its own `amazonses.com` signature and "doesn't validate DKIM signatures that you manually add" **[V]** | |
| **Message-ID** | "If you provide a Message-ID header, Amazon SES overrides the header with its own value", and SES says "Don't sign the following fields: Message-ID, Date, Return-Path, Bounces-To" **[V]**. Kin's SES signing profile must leave those out (a change to `mail.md` D8's profile for this transport), store the SES message id against the sent `Email` so replies thread, and must not rely on its own Message-ID to find a sent message after a lost response (`client.md` 3.2 does) | `header-fields.html`, `send-email-authentication-dkim-manual.html` |
| DKIM2, DANE, MTA-STS, REQUIRETLS | SES's behaviour, not Kin's: `mail.md` D7 (sign at exit with the envelope) is impossible through SES, and R3 ("latest standards") holds for outbound only in direct mode (`cloud.md` 2.5) | |
| Bounces | Arrive as SES notifications (SNS or EventBridge), not DSNs; Kin turns them into JMAP `EmailSubmission` delivery status [I] | |

### 6.8 The alternative: a tiny always-on SMTP edge

The edge is the same Kin image started as `kin serve --roles smtp-in` (and optionally `submission`, `egress` and
the IMAP gateway), on the smallest instance with a stable public IPv4 address. It accepts SMTP, makes every
decision of `mail.md` section 4 in session, seals before answering 250 (`e2ee.md` D3), writes the sealed objects
to the bucket and enqueues the delivery record (SQS, or a direct database write), and holds no state of its own.
For recipient checks it reads a small directory snapshot (address to account and epoch inbound public key) that
the core publishes to the bucket whenever it changes, so the edge needs neither the database nor any private
key [I].

| Cloud | Smallest edge | Monthly | Notes |
|---|---|---|---|
| AWS | `t4g.nano` (2 vCPU, 0.5 GiB) $0.0042/h + public IPv4 $0.005/h + 8 GB gp3 | $3.07 + $3.65 + $0.64 = **$7.36** **[V]** (EC2 price-list file) | PTR by `aws_eip_domain_name`; outbound 25 blocked until AWS approves (`cloud.md` 2.1) |
| AWS Lightsail | 0.5 GB bundle with IPv4 | **$5.00** **[V]** (`cloud.md`) | No instance role; PTR only by request form (`cloud.md` 2.1) |
| DigitalOcean | 512 MiB Droplet | **$4.00** **[V]** (`cloud.md`) | Inbound 25 works; outbound 25, 465 and 587 blocked: relay on 2587 or an HTTPS API (`cloud.md` 1) |
| Azure | `Standard_B2pts_v2` (2 vCPU, 1 GiB, Arm) + static IPv4 | $6.13 + $3.65 = **$9.78** **[V]** (`cloud.md`) | Outbound 25 blocked except Enterprise Agreement subscriptions |
| Fly.io (not a target) | 256 MB Machine, auto-start on a TCP connection | $2.19 running all month; while stopped, $0.15 per GB of root filesystem plus running time; dedicated IPv4 $2 **[V]** | About 2 s to wake on the first SMTP connection, which senders tolerate [I]; no PTR, so outbound must relay |

Crossover with SES receiving on AWS: $7.36 ÷ ($0.10 per 1,000) = 73,600 messages a month [I]. At the assumed
1,000 inbound messages per user-month the edge is cheaper from about 74 users, and sooner once spam that SES
would accept and bill is counted. Beyond price it keeps refusal in session, sealing
before 250, the operator's own reputation and DNSBL policy, and an MX host name in the provider's zone that can
move between modes without customer DNS changes. What it costs: one machine to patch (a minimal OS, one
container, one open port) and a single point of failure unless there are two (a second edge in another zone is
another $7.36, and a lower-priority MX can be SES itself as a fallback, at the price of SES's plaintext role for
the messages that take that path [I]).

Decision: on AWS, the edge is the default inbound path of the serverless mode (8.6); SES receiving is the
zero-idle option (8.3). Strongest alternative: SES receiving everywhere on AWS. It loses on cost from about 74
users, on the MX lock-in (6.5), on in-session refusal and on sealing before 250.

### 6.9 Azure and DigitalOcean

Neither has an inbound mail service (5.2, 5.3), so mail always reaches a Kin listener: the box, the cluster's
instances, an edge VM or Droplet, or on Azure a Container App with TCP ingress in a virtual-network environment
(5.2). Outbound on both needs a relay or an egress node (`cloud.md` 2.5): SES from outside AWS works on 587 from
Azure and on 2587 or 2465 from DigitalOcean (`cloud.md` 2.5, SES ports) **[V]**; ACS Email should not be the
Azure default given its retirement (5.2).

---

## 7. The serverless database question

### 7.1 What Kin's server asks of a database

With sealed accounts the server stores ciphertext blobs in the bucket and a small readable index in the
database: the RFC 8621 metadata set plus key references (`e2ee.md` D4), delivery records, the change log with
one modification sequence per account (`storage.md` decision 14), queue rows, push subscriptions, sessions, domains and
Kith policy data. Every query is keyed by tenant and account: get by id, list by mailbox and time, changes since
a modseq. There is no cross-account search, no server-side full-text search for sealed accounts (the client
indexes, `e2ee.md` D13) and no reporting. JMAP does need multi-row transactions per account (an `Email/set`
touches the email, its mailbox memberships, counters and the change log), which is why `storage.md` rejects
a pure object-store design for version 1. Postgres-only features in the current designs: `FOR UPDATE SKIP LOCKED`
for the queues and `NOTIFY` as a push hint (`storage.md` decision 16 and section 3.7), and a `tsvector` index for
hosted accounts (`storage.md` decision 15).

### 7.2 Options compared

Light load = 1 to 10 users with the usage of section 18 [A]. Costs per month.

| Option | Idle | Light load | Cold start | From functions | What Kin's store interface would need | Verdict |
|---|---|---|---|---|---|---|
| **Aurora PostgreSQL Serverless v2, auto-pause, express configuration** | Storage only ($0.10 per GB-month) **if nothing connects** | $18 (0.5 ACU for 10 h a day) to $44 (0.5 ACU around the clock, which inbound mail and jobs easily cause) **[V]** prices, [I] hours | ~15 s resume, 30 s or more after a day paused **[V]** | `sqlx` over the internet access gateway with IAM tokens; no VPC, no NAT, no proxy **[V]**; warm environments' idle connections keep it awake, so set `idle_session_timeout` [I] | Nothing: it is Postgres | Works unchanged; expensive once used; the 15 s wake must be tolerated by every caller |
| Aurora Serverless v2 without pause (0.5 ACU floor) | $43.80 + storage **[V]** | same | none | as above | Nothing | Pricier than RDS `db.t4g.micro` Multi-AZ ($23.36, `cloud.md`) for steady load |
| **Aurora DSQL** | Storage only ($0.33 per GB-month after 1 GB free) **[V]** | About $0: an estimated 2,500 DPU per user-month fit the free 100,000 DPU [I] (a `SELECT` by index cost 0.059 DPU and an `INSERT` 0.037 DPU in AWS's examples **[V]**) | None; connections up to 60 minutes, 100 new connections per second per cluster, 10,000 open **[V]** | `sqlx` with IAM tokens (`aurora-dsql-sqlx-connector` 0.2.2, Apache-2.0, from `awslabs/aurora-dsql-connectors` **[V]**, not evaluated) | No PL/pgSQL, no triggers, no temporary tables, no `TRUNCATE`; one database and at most 10 schemas per cluster; optimistic concurrency: conflicts return SQLSTATE 40001 (`OC000`, `OC001`) and must be retried; at most 3,000 rows and 10 MiB changed per transaction, 5-minute transactions, 128 MiB per query operation, 1 KiB keys, 2 MiB rows **[V]**; no row locks, so no `SKIP LOCKED` queue [I]; `LISTEN/NOTIFY` not documented, treat as absent [I]. Foreign keys, sequences and identity columns are supported **[V]** | **The serverless database to target**, if Kin's SQL stays inside this subset (7.4) |
| Neon (AWS regions) | Storage only ($0.35 per GB-month on Launch) | $0.106 per CU-hour while active; free plan 100 CU-hours per project **[V]** | "Within a few hundred milliseconds" after 5 minutes idle **[V]** | Plain Postgres, pooled endpoint | Nothing | Good outside AWS's own services; third-party processor; Azure regions are gone (5.2) |
| DynamoDB on demand | Storage only ($0.25 per GB-month; 25 GB free [R]) | Cents | None | HTTPS API, no connections | A second store implementation: key design per access path, transactions of at most 100 items [R], no SQL, counters by atomic update | Keep possible, do not build (7.4) |
| Cosmos DB serverless | Storage only | $0.25 per million RU **[V]** | None | HTTPS | Same as DynamoDB | Only if Azure serverless becomes a goal |
| SQLite per tenant: Turso, Cloudflare D1, Litestream | Near zero | Near zero | Low | HTTP or embedded | A per-tenant database router; single writer per database; D1 only inside Workers. Turso is being acquired by Supabase (announced 2 Oct 2026 per the page's metadata) **[V]**; Litestream 0.5.18 (3 Nov 2026) **[V]** | Interesting for many tiny tenants; a second store; not now |
| Object storage only: S3 conditional writes, SlateDB | Storage only | Per request | None | HTTPS | A log-structured design on `If-None-Match` and `If-Match` (S3 since 2024 **[V]**; not on every S3-compatible store, `storage.md` 3.5); SlateDB 0.18.1 (7 Nov 2026) is pre-1.0 and "batches writes", with durability only after `await_durable()` (`storage.md` 2.7) **[V]** | Rejected for version 1 by `storage.md`; the sealed blob store already is one |

### 7.3 Is "Postgres everywhere, with a pause-to-zero Postgres in serverless mode" good enough to start?

Yes, with one correction: the serverless Postgres to plan for is **Aurora DSQL**, not a paused Aurora instance.

- A paused Aurora is cheap only while nothing touches it. A public MX receives spam around the clock, jobs run
  on timers, and a warm Lambda keeps idle connections open, so a lightly used deployment's database stays awake
  and costs $18 to $44 a month (7.2) before any user is active, which is more than the $17 to $21 box (18). The
  15 to 30 second resume is also paid by whoever touches it first, including a sender's SMTP session if the edge
  writes to the database before answering [I].
- DSQL bills work, not time: its idle cost is storage, it has no resume delay, and its free tier covers a small
  deployment entirely [I]. Its price is the PostgreSQL subset of 7.2, which matters only for features Kin can
  confine to adapters (queues, notifications) or avoid (procedures, triggers, temporary tables, long
  transactions).
- Box and cluster keep plain Postgres 18, and the queue and push hint keep using `SKIP LOCKED` and `NOTIFY`
  there, inside their adapters.

So the plan is: one SQL schema and one set of queries, written to run on both Postgres and DSQL; Postgres for
box and cluster; DSQL (or Aurora with express configuration, accepting its floor) for serverless. Strongest
alternative: a DynamoDB store for serverless. It loses because it is a second implementation of every query and
transaction, and DSQL removes the only reason to write it (idle cost) [I]. Confidence: medium; nobody has run
Kin's queries on DSQL yet, and the DPU estimate is a guess until measured.

### 7.4 What to keep abstract now, so that a non-Postgres store stays possible

Rules for the code, cheap now and expensive later [I]:

1. **Repositories, not SQL, at the port.** `kin-core` defines per-aggregate traits (accounts, mailboxes,
   messages and memberships, change log, blobs index, queue, push subscriptions, collab records) with in-memory
   fakes (`conventions.md` 9); `kin-server` implements them on `sqlx`. No SQL type or Postgres error leaks
   through a trait.
2. **Ids from the application** (`storage.md` decision 13: email ids from `receivedAt` in microseconds, unique
   per account), never `SERIAL`, and no `nextval` in handlers (`storage.md` decision 19).
3. **Bounded transactions:** at most 3,000 rows and 10 MiB, short (seconds), and **retry on SQLSTATE 40001**
   everywhere, with every transaction body idempotent. Bulk work (imports, retention sweeps) runs as chunked jobs.
4. **No session state in the database**: no temporary tables, no session-level advisory locks, no `SET`
   outside a transaction, no `LISTEN` in request handlers.
5. **No procedural SQL**: no PL/pgSQL, no triggers; constraints and foreign keys are fine.
6. **Queue and notifications are ports**: `JobQueue` (Postgres `SKIP LOCKED`, SQS) and `Bus` (in-process,
   `NOTIFY`, NATS, AMQP, SNS/SQS, managed sockets) (17).
7. **Modseq allocation behind one method.** `storage.md` decision 14 takes it with `UPDATE ... RETURNING` under
   the account row lock; on DSQL the same statement becomes an optimistic update that conflicts and retries, so
   the design carries over [I], but hot accounts will see retries (risk K2).
8. **Search behind a trait** (`storage.md` decision 15 already does this): `tsvector` on Postgres, nothing on DSQL
   (sealed accounts search on the client; a hosted account on DSQL would need Tantivy segments in the bucket).
9. **A CI lint** that fails on `LISTEN`, `NOTIFY`, `SKIP LOCKED`, `CREATE TEMP`, `TRUNCATE`, `CREATE TRIGGER`,
   `LANGUAGE plpgsql` and `SERIAL` outside the adapter modules, and a scheduled job that runs the store test
   suite against a real DSQL cluster (the free tier covers it) (9.4).

---

## 8. The hosting modes

Costs below come from `scratch-hosting/calc/costs.py` with the usage assumptions of section 18, AWS prices
verified today, and `cloud.md`'s prices for DigitalOcean and Azure. They exclude domains, support plans and the
operator's time. At 1,000 users every AWS mode puts CloudFront's $15 Pro flat-rate plan in front of HTTP, because
it is cheaper than 900 GB of direct egress at $0.09 per GB ($81).

### 8.1 (a) Box: one container, everything in-process

```
 Internet --25/465/443/80--> VM --> kin (all roles: http, smtp-in, submission, jobs, push hub, ACME)
                                    |-- postgres (container, loopback) -- volume
                                    '-- bucket (blobs, backups)          outbound: relay or direct
```

This is the published image in `serve` mode on one VM (`product.md` 3.2, `cloud.md` 4.2): the push hub is an
in-process broadcast feeding WebSocket and SSE streams, the queue is Postgres `SKIP LOCKED`, the scheduler is an in-process
ticker, TLS is in-process ACME.

| | |
|---|---|
| Cost | AWS `t4g.small`: **$18.31** idle, $18.39 for 1 user, $19.07 for 10, about $152 for 1,000 on a `t4g.large` (8 GiB) with 2 TB in S3 [I]. DigitalOcean $17.00 (2 GiB Droplet + Spaces). Azure $21.16 (`B1ms` + address + disk) (`cloud.md` 3) |
| Cold start | None. A restart takes seconds; SMTP senders retry |
| Limits | One machine's CPU, memory and disk; a single point of failure; 1,000 users on one box is a capacity guess [I] |
| Degrades | Nothing functional: every protocol, port, SSE without caps, direct delivery where the provider allows port 25 |
| Security posture | The operator patches the OS, Docker, the image and Postgres (unattended upgrades, `cloud.md` 6); exposed: 25, 465, 443, 80; a host compromise exposes metadata, DKIM and TLS keys, never sealed content (`cloud.md` 6.3) |
| Terraform | About 15 to 25 resources per cloud: VM, address, firewall, bucket(s), DNS records, instance identity, cloud-init (`cloud.md` 5) [I] |

### 8.2 (b) Cluster: stateless instances, managed Postgres, object storage, a bus

```
 Internet --> TCP load balancer (PROXY v2) --> kin x N (same image; roles may differ per pool)
                                               |-- managed Postgres (LISTEN/NOTIFY = bus)
                                               '-- bucket
```

| | |
|---|---|
| Cost | AWS: **$76.22** idle (2 × `t4g.small`, NLB, RDS `db.t4g.micro` Multi-AZ), about $223 for 1,000 users [I]. DigitalOcean about $56 (2 Droplets, $12 load balancer, $15.15 Postgres without standby). Azure about $68 without database HA, about $320 with it (`cloud.md` 1, 3) |
| Cold start | None |
| Limits | The Kith hub is single-instance today, so this mode is blocked on hub high availability (`cloud.md` risk K1) |
| Degrades | Nothing; SSE streams reconnect to any instance with `Last-Event-ID` |
| Security posture | As (a) per instance; the database is patched by the provider |
| Terraform | About 35 to 60 resources: plus load balancer, target groups, database, subnets, security groups, scaling group, secrets [I] |

### 8.3 (c) Serverless on AWS (SES receiving)

```
 browsers --> CloudFront --/      --> S3 (web client, manifests, service worker)
                         --/jmap/ --> Lambda kin-http (function URL + secret header) --> DSQL | Aurora express
 AppSync Events <-- publish hints (account, modseq) -- kin-http, kin-ingest, kin-jobs
 MX --> SES --> S3 raw --> SQS --> Lambda kin-ingest --> sealed S3 + database
 SQS jobs + EventBridge Scheduler --> Lambda kin-jobs (outbound via SES API, reports, retention)
 Web Push --> browser push services
```

| | |
|---|---|
| Cost | With DSQL: **$1.50** idle (KMS key and Route 53 zone), $1.72 for 1 user, $3.65 for 10, about $265 for 1,000, of which $128 is SES receiving [I]. With Aurora: from $1.60 if nothing wakes it to about $45 when inbound mail keeps it awake; about $417 for 1,000 users at 2 ACU [I] |
| Cold start | Lambda 250 to 450 ms on a cold environment [I] (3.4); DSQL none; Aurora 15 to 30 s after a pause **[V]**, hidden from users by the local replica, not from ingest |
| Limits | 30-minute invocations; 6 MB request and response bodies (so uploads and downloads go to S3 directly); 1,000 concurrent executions by default; SES's 40 MB message limit; DSQL's transaction limits (7.2). The Kith hub cannot run on Lambda while it keeps its state in files, so until it stores state in a database this mode needs one small always-on host for it (risk K1), which the costs here exclude |
| Degrades | No SMTP submission, no IMAP (nothing listens); no in-session refusal, no sealing before 250, no ARC/DNSBL decisions at SMTP time (6.4); outbound standards are SES's (6.7); the event stream for standard JMAP clients is `closeafter=state` only; presence at about one update per second |
| Security posture | No OS to patch; AWS patches `provided.al2023` **[V]**. The operator redeploys Kin for its own fixes. Main risks: IAM (one role per function, least privilege), a function URL that is public by nature (Kin rejects any request without CloudFront's secret header before doing work, and reserved concurrency caps the damage), denial of wallet (reserved concurrency caps, a flat-rate CloudFront plan with no overages, budgets and alarms), SES as a plaintext reader (6.6), Aurora's public gateway where any connection attempt wakes the instance **[V]** |
| Terraform | About 60 to 100 resources: CloudFront, certificates, three buckets with policies and notifications, four functions with roles, function URL and permissions, AppSync Event API, SQS and DLQs, scheduler group, SES rule set and rule, KMS, parameters, the database, log groups, alarms, budget [I]. Customer domains (SES identities, DKIM, MAIL FROM) are created by Kin at runtime through the SES API, not by Terraform |

### 8.4 (d) The nearest equivalent on Azure: Container Apps

Azure has no Rust-friendly function platform (5.2), no inbound mail service and no scale-to-zero Postgres, so the
Azure analogue of serverless is the **box image on Container Apps**: one container app with HTTP ingress (443,
managed certificates) and external TCP ingress (25, 465) in a virtual-network environment, minimum one replica so
the SMTP listener is always there, Postgres Flexible Server, Blob Storage, Web PubSub only if more than one
replica serves push.

| | |
|---|---|
| Cost | About **$24** idle to $26 for 10 users [I]: a 0.25 vCPU and 0.5 GiB replica at idle rates after the free grant, about $4 to $5; Postgres `B1ms` $12.41 plus 32 GiB at $0.115; Blob pennies; an address or load balancer for the VNet environment assumed at $3.65 [A]. About $270 for 1,000 users with egress [I] |
| Cold start | None at minimum one replica. Scale-from-zero for the HTTP side works by HTTP rule; whether a TCP connection that arrives at zero replicas is held while one starts is not documented (`cloud.md` 4.5) |
| Limits | Idle request timeout 4 minutes by default (up to 30), harmless with a 25 s ping; outbound 25 unsupported, so outbound relays; an extra replica needs the cluster mode's bus |
| Degrades | Nothing functional compared with the box |
| Security posture | Microsoft patches the host; the operator patches the image and nothing else |
| Terraform | About 25 to 40 resources: resource group, VNet and subnet, environment, app, Postgres, storage account, Key Vault, managed identity, role assignments, DNS [I] |

Azure Functions with a Rust custom handler loses to this: custom handlers are a proxy ("isn't a standard
reverse proxy"), HTTP triggers must respond within 230 s, one app per plan, and the function host adds its own
start-up of up to 30 s **[V]**.

### 8.5 (e) DigitalOcean beyond a Droplet

Nothing on DigitalOcean improves on the box (5.3): Functions cannot run Rust and return at most 1 MB; App
Platform cannot accept SMTP, has scale-to-zero only in private preview, and puts Cloudflare in the path; managed
Postgres never pauses; MicroVMs are not reachable by a browser. A hybrid there would cost more than the box: an
App Platform container ($5) plus managed Postgres ($15.15) plus Spaces ($5) plus an edge Droplet for mail ($4)
is $29.15 against $17 [I]. DigitalOcean gets **box** and **cluster** (Droplets, a load balancer, managed Postgres,
Spaces), and nothing else.

### 8.6 (f) Hybrid: a tiny always-on mail edge in front of otherwise serverless parts

```
 MX --> edge VM (kin --roles smtp-in[,submission,imap,egress]) --sealed objects--> S3
                    |  reads: directory snapshot from S3            --enqueue--> SQS --> kin-ingest --> DB
 everything else as in (c)
```

| | |
|---|---|
| Cost | With DSQL: **$8.86** idle, $8.94 for 1 user, $9.72 for 10, about **$140 for 1,000**, the cheapest AWS layout at that size [I]. With Aurora add up to $43.80 for a database that inbound mail keeps awake |
| Cold start | The edge: none. The rest: as (c) |
| Limits | The edge is one instance unless doubled ($7.36 more); outbound from the edge needs AWS to lift the port-25 block, otherwise SES. Until the Kith hub is stateless it can run on the edge instance, which then holds the hub's signing keys (risk K1) |
| Degrades | Nothing on inbound (refusal in session, sealing before 250, own DNSBL and reputation); submission and IMAP come back through the edge; outbound as (c) unless direct delivery is allowed |
| Security posture | One small VM with one or two open ports and no private keys or database credentials on it (it seals to public keys and writes only to the bucket and the queue) [I]; everything else as (c) |
| Terraform | (c) plus about 10 resources: instance, address and PTR, security group, instance role with put-only bucket and send-only queue permissions [I] |

On Azure the same idea is (d) itself (Container Apps already takes TCP). On DigitalOcean it does not pay (8.5).

### 8.7 Order to build them in

1. **Box**, with the first release (`product.md` M0 and M1). It is the image, the demo, the cheapest real
   deployment on every target, and it exercises every port with in-process adapters.
2. **Cluster**, when the Kith hub can run more than one instance. It forces the stateless rules (9.2), Postgres
   `NOTIFY` as the bus and the PROXY-protocol client address, which every later mode needs anyway.
3. **AWS hybrid (f)**, the first serverless mode: Lambda for HTTP, jobs and ingest, AppSync Events for push, SES
   for outbound, DSQL or Aurora, and the edge role of the same image for inbound. It keeps all mail invariants and
   is the cheapest AWS layout at 1,000 users.
4. **AWS full serverless (c)**, by swapping the edge for the SES inbound adapter: for trials, demos and dormant
   deployments that must cost about $1.50 a month, with SES's trade-offs stated in the admin console.
5. **Azure Container Apps (d)**, as a Terraform module for the existing image, when an Azure user asks for it.

Strongest alternative: serverless first, because the owner calls it an advantage. It loses because the
serverless mode needs every port to have a second adapter, a second mail-intake path and a database subset, all
of which must also work in the box anyway, and because the box is cheaper than serverless for any deployment
that is actually used unless the database is DSQL (18). Building the cluster second costs little extra: its
rules are the serverless rules. The code rules of 9.2 apply from the first commit, so that steps 3 and 4 are
adapter work, not a rewrite.

---

## 9. One codebase and one image for every mode

### 9.1 Ports and adapters

The domain logic (JMAP methods, ingest pipeline, outbound queue logic, collab relay, Kith checks) lives in
`kin-core` and depends only on the ports below; `kin-server` holds the adapters and the binary `kin`
(`conventions.md` 9). Trait sketches are in section 17.

| Port | Box | Cluster | AWS serverless | Azure Container Apps | Tests |
|---|---|---|---|---|---|
| HTTP edge | `hyper` listener with `rustls` and HTTP/2, the `axum` router | same, behind a TCP balancer with PROXY v2 | the same router through `lambda_http::run_with_streaming_response` (function URL); fallback: plain listener under the Lambda Web Adapter | plain listener behind ingress | `axum` test client |
| Inbound mail | SMTP listener (decides before 250) | same, any instance | SES → S3 → SQS event (already accepted), or the edge's SMTP listener | SMTP listener via TCP ingress | SMTP client in tests; SES events from fixtures and the AWS Emulator |
| Outbound mail | direct SMTP, smarthost, or sandbox capture (`mail.md` 9.1) | same | SES v2 API (capabilities: rewrites Message-ID, no DKIM2) | smarthost or SES over 587 | sandbox adapter, `mailpit` |
| Background jobs | Postgres queue with `SKIP LOCKED` and an in-process ticker | same, any instance leases | SQS event-source mapping; EventBridge Scheduler one-time schedules for anything later than SQS's 15-minute delay | Postgres queue; Container Apps jobs for cron | in-memory queue; AWS Emulator |
| Bus (between instances) | in-process broadcast | Postgres `LISTEN/NOTIFY` hints; NATS, AMQP, SNS+SQS as options (`collab.md` 4.3.10) | publish-only: the publisher calls the push adapter directly | in-process, or Web PubSub when scaled out | in-memory |
| Push to clients | Hub with WebSocket and SSE + Web Push | The same hub fed by the bus + Web Push | AppSync Events (or API Gateway WebSocket) + Web Push + `closeafter=state` SSE | Hub (WebSocket and SSE) + Web Push | in-memory recorder; a local Web Push receiver |
| Blob store | `object_store` on a directory or S3-compatible bucket (`storage.md`, `cloud.md` 3.4) | bucket | S3 with presigned PUT and GET | Blob Storage with SAS | local directory, MinIO or Garage |
| Database | Postgres 18 in the compose file | managed Postgres | DSQL, or Aurora express | Postgres Flexible Server | Postgres in CI; scheduled DSQL run |
| Browser sessions (`client.md` decision 12) | A `sessions` table: the `__Host-kin_session` cookie is an opaque 256-bit id; the row holds the Kith tokens sealed under a server key; an in-process cache | same table, any instance | same table in DSQL or Aurora, one indexed read per request; no cache needed for correctness | same table | in-memory repository |
| Secrets and configuration | `KIN_*` variables and `KIN_*_FILE` files (`conventions.md` 9) | same, or the provider's secret store | Parameter Store or Secrets Manager, read at init | Key Vault through managed identity | files |
| TLS and certificates | in-process ACME for every hosted name including `mta-sts.<domain>` (`cloud.md` 4.1) | in-process ACME with a shared certificate store in the database | ACM for the provider's own names on CloudFront; customer `mta-sts.<domain>` hosts get certificates by ACME HTTP-01 (`dns.md` decision 13), imported into ACM [I] | managed certificates, or in-process ACME | a test CA |
| Time, ids, randomness | system | system | system; re-seeded after any snapshot restore (MicroVM and SnapStart warnings) **[V]** | system | fakes |

### 9.2 The rules this imposes on the code

1. **No state between requests that correctness depends on.** Caches are allowed if bounded, derived and safe
   to lose. Session, rate-limit and lease state lives in the database or the platform. This answers `client.md`
   8.5's open point: browser sessions are database rows in every mode, not sealed stateless cookies (H20).
2. **Every handler is idempotent.** Mutating requests carry or derive a key: JMAP creation ids plus an
   `Idempotency-Key` header (which `client.md` 3.2 asks for), the SES message id for ingest, a job key for jobs.
   Lambda "does not guarantee exactly-once processing", and longer timeouts "widen the window for retries and
   duplicate deliveries" **[V]**.
3. **Bounded request time.** API handlers finish within 25 s (inside API Gateway's 29 s and every balancer's
   defaults); longer work becomes a job.
4. **Uploads and downloads go straight to object storage.** Presigned PUT (multipart for large files) and a
   redirect to a presigned GET; Lambda's 6 MB body limit and 2 MB/s streaming beyond 6 MB make proxying useless
   **[V]**. Standard JMAP clients still use `uploadUrl`; in serverless mode Kin advertises `maxSizeUpload` of
   6 MB and supports chunked blobs (`jmap.md`: `blobext-05`) so they can still upload large files [I].
5. **Streams can be cut and resumed.** Every SSE stream has a lifetime cap and an event id; every download
   supports `Range`; every job checkpoints its progress in its own row.
6. **Startup budget.** No network I/O before the first request except reading configuration; database
   connections are opened lazily. Init under 200 ms (Lambda allows 10 s, Web Functions 10 s, Azure's function host
   30 s **[V]**), and a Lambda zip under 15 MB compressed (3.4).
7. **Short-lived database sessions.** Small pools, `idle_session_timeout` on the server side, transparent
   reconnects, retry on SQLSTATE 40001, transactions within the DSQL limits (7.4).
8. **Nothing polls on a short timer in serverless mode.** Periodic work is a job with a schedule; a one-minute
   sweeper would keep a paused database awake [I].
9. **No local disk except caches.** Lambda's `/tmp` is ephemeral and shared by concurrent invocations on Managed
   Instances **[V]**.
10. **Graceful shutdown** on SIGTERM: stop accepting, finish in-flight work, release leases (`mail.md` 9.2;
    Lambda sends SIGTERM to extensions **[V]**).
11. **Trust the client address only from a configured proxy** (PROXY v2, a CloudFront header with a shared
    secret, the SES `Received` header); everything else is the transport's peer (`cloud.md` 4.1, `mail.md` 9.2).
12. **Bus and push carry ids and state strings only** (`e2ee.md` D25), in every mode, so a managed service never
    holds content.
13. **Every port has an in-memory fake**, and the domain tests run against the fakes (`conventions.md` 9).

### 9.3 How a mode is selected

One workspace, one binary target (`kin`), two build profiles, configuration at run time.

- **Configuration selects adapters.** `KIN_MODE=box|cluster|aws|aca` sets defaults; each adapter can be
  overridden by a URL-shaped variable: `KIN_DATABASE_URL`, `KIN_BLOB_STORE=s3://bucket?region=...`,
  `KIN_QUEUE=postgres|sqs://...`, `KIN_BUS=local|postgres|nats://...|amqp://...`,
  `KIN_PUSH=sse,webpush|appsync://...|apigw-ws://...`, `KIN_MAIL_IN=smtp|ses-s3://...`,
  `KIN_MAIL_OUT=sandbox|direct|smtp://...|ses://region`, `KIN_TLS=acme|files|platform` [I]. A startup check
  rejects combinations that cannot work (for example `KIN_BUS=local` with more than one instance registered).
- **Roles select what a process does** (`cloud.md` 4.5): `kin serve --roles http,smtp-in,submission,jobs,egress`;
  the box runs all of them, a cluster pool or the edge runs a subset.
- **Lambda is a role launcher, not a separate program**: `kin lambda http|ingest|jobs|push` runs the Lambda
  Runtime API loop through `lambda_runtime` and `lambda_http`, and is chosen automatically when
  `AWS_LAMBDA_RUNTIME_API` is set [I]. The same handlers run in `kin serve`.
- **Cargo features exist for size, not for behaviour.** `ecosystem.md` makes every bus, GraphQL and serverless
  adapter a cargo feature of `kin-server`, off in the default build, and picks one static musl binary per
  architecture shipped in two images, `slim` (distroless/static) and `aio` (Alpine with PostgreSQL 18) **[V]**
  (`ecosystem.md` 5, 8). The published images should be built with the features of every supported mode (`aws`,
  `azure`, `smtp`, `lambda`), so that one published image runs anywhere (`product.md` 3.2). The Lambda artifact is
  the same static binary built from the same commit with only `lambda,aws` and without the web client, zipped as
  `bootstrap` (`ecosystem.md` expects the static file to run on `provided.al2023` [A]), to stay inside the size
  budget of 3.4. Both come from one `cargo xtask dist` [I].
- **Strongest alternative: separate binaries per platform** (a `kin-lambda` crate wrapping `kin-core`). It loses
  because every fix must reach two entry points with their own configuration parsing, and the published image
  could not double as the Lambda container image.

### 9.4 Testing every mode in CI without cloud accounts

| Need | Tool | Licence and status, 2026-11-22 | |
|---|---|---|---|
| AWS APIs (S3, SQS, SES v2 including inbound receiving to S3, DynamoDB, Scheduler, Secrets Manager, RDS Data API) | **AWS Emulator** (`aws/aws-emulator`), official: a local emulator of the AWS APIs, "no AWS account" needed; **embedded mode for tests written in Rust with the AWS SDK for Rust**, one isolated instance per test; fidelity scores published per release; releases many times a day (v1.0.577 today); telemetry on by default (`--telemetry off`); no pull requests accepted | CC0-1.0 (vendored code Apache-2.0) **[V]**. Gaps are tracked as files; one is `apigatewaymanagementapi-is-untestable-end-to-end-the-websocket`, and a recent fix is `s3-ses-sesv2-inbound-email-receiving-never-completes` **[V]**. Building from source needs "at least 100 GB of free disk for `target/`" **[V]**, so CI should cache it or use the packages | |
| AWS, as a Docker service | **floci** (MIT, a Quarkus native image, 2.5.0 on 15 Nov 2026; Lambda, SES, SQS, Aurora DSQL, Web Functions and MicroVMs listed), **MiniStack** (MIT, Python, v1.5.43 on 19 Nov 2026), **kumo** (MIT, Go, 83 services, v0.33.1), **fakecloud** (AGPL-3.0, a single binary also published on crates.io, "SES inbound -> S3/SNS/Lambda" wiring, v0.52.0), **moto** (Apache-2.0, 5.2.5) **[V]** | AGPL is acceptable for a CI tool that is never distributed with Kin [I] | |
| LocalStack | Since 23 Mar 2026 one image that needs an account and an auth token, "including in CI"; the free Hobby plan is for non-commercial use; free Ultimate licences for non-commercial open-source projects whose owner is not a for-profit entity **[V]** | Usable only if Kin qualifies; not needed given the above | |
| Lambda runtime | `cargo lambda watch` emulates the Runtime API and function-URL events locally **[V]**; the AWS Lambda Runtime Interface Emulator for container images [R] | MIT; Apache-2.0 | |
| Aurora DSQL | No emulator runs DSQL's SQL dialect [I]; floci and LocalStack emulate the control plane **[V]** | Lint plus a scheduled run against a real cluster on the free tier (7.4) | |
| Azure | **Azurite** (MIT, 3.38.0 on 19 Nov 2026) for Blob and Queue; Service Bus emulator (installer scripts MIT, the emulator under separate terms); Cosmos DB emulator (Docker, own licence) **[V]** | | |
| Cloudflare (not a target) | Miniflare and `workerd` in `workers-sdk` (wrangler 4.166.0 on 20 Nov 2026) **[V]** | | |
| SMTP | `mailpit`, `smtp4dev` as capture servers (repositories saved by the previous agent) **[V]**; Kin's own sandbox mode (`mail.md` 9.1) | | |
| The modes themselves | Compose files per mode: box (one `kin`, Postgres); cluster (two `kin`, Postgres, HAProxy with PROXY v2); "aws-local" (`kin serve` with `KIN_QUEUE=sqs://`, `KIN_MAIL_IN=ses-s3://` and the push adapter against floci or the AWS Emulator; AppSync Events coverage in the emulators was not checked) [I] | | |

Every pull request runs the domain tests on fakes and the adapter suites on emulators; the cloud itself is tested
by `cloud.md` 5.13's module tests and by a scheduled deployment, not on every commit.

### 9.5 The later requirements (R15 to R19) in each mode

| Requirement | Box and cluster | AWS serverless | Note |
|---|---|---|---|
| R15 app manifests | Served by `kin` from the embedded web client, one manifest per app scoped by path (`cloud.md` 4.7) | Served by CloudFront from S3, with `Cache-Control: no-cache` on manifests and the service worker so an update is never stranded; the same origin as `/jmap` so the service worker's scope covers the API [I] | Nothing mode-specific beyond cache headers |
| R16 offline sync | `/changes` with tombstones kept 30 days (`cloud.md` 4.7, `jmap.md` D11) | Same. The local replica also hides Lambda cold starts and a database resume (finding 12) | Push transports differ by mode; `/changes` is the source of truth in all of them |
| R17 version history | Immutable, content-addressed objects in the bucket and a signed DAG (`collab.md` D16); no server-side git process | Same, which suits functions: nothing long-running, every write a create | Bucket versioning is for recovery only (`cloud.md` 4.7) |
| R18 fan-out through a bus | In-process; Postgres `NOTIFY`; NATS, AMQP, SNS+SQS adapters (`collab.md` D18) | Publish-only to AppSync Events and Web Push; SNS and SQS carry internal events (SES feedback, jobs) | Ids and state strings only (`e2ee.md` D25) |
| R19 GraphQL | The same router; subscriptions ride the push port (SSE or WebSocket) | Queries and mutations through the function URL; subscriptions through the managed socket. Do not use AppSync's own GraphQL service as Kin's API: it would need a second set of resolvers | The schema belongs to `api.md` |

---

## 10. Prior art

### 10.1 Mail on serverless parts

| Project | What it is | Licence, activity | Lesson for Kin |
|---|---|---|---|
| `0x4447/0x4447_product_s3_email` | "A serverless email server on AWS using S3 and SES": SES receives, S3 stores, Lambda processes and sends | MIT; about 3,055 stars; last push 15 Jul 2026 **[V]** (GitHub API) | The pattern works and is popular; it has no mailbox protocol, so a client reads S3 objects. Kin adds JMAP, sealing and an index |
| `harryzcy/mailbox` | "Versatile email infrastructure on AWS serverless": SES, Lambda, API Gateway, DynamoDB, SQS [V2] | MIT; Go; 253 stars; pushed 22 Nov 2026 **[V]** | DynamoDB as the index is the usual choice here; an API instead of JMAP or IMAP |
| `arithmetric/aws-lambda-ses-forwarder` | Forwarding with SES and Lambda | MIT; about 1,726 stars; pushed Jan 2025 **[V]** | Forwarding through SES must rewrite the From and Return-Path to pass DMARC, which is `mail.md` 5.6's problem in another form |
| `mlhpdx/email-delivery` | SES to S3, mailboxes indexed in DynamoDB, change broadcasts | MIT; C#; 24 stars; pushed Jun 2026 **[V]** | Closest in shape to Kin's (c) mode, at toy scale |
| `seelang2/ses-imap` | An IMAP server over SES and S3 | MIT; last push 2016 **[V]** | Abandoned; a stateful protocol on top of serverless storage was the hard part |
| Cloudflare Email Routing and Email Workers | Inbound mail delivered to a function, free and unlimited; sending in beta **[V]** (5.4) | Proprietary service | The cleanest "inbound mail as an event"; tied to Cloudflare DNS |
| SES Mail Manager | Managed SMTP ingress with traffic policies, rule sets, address lists, archiving and add-ons (Trend Micro, Spamhaus on higher plans) **[V]** | AWS service | What a multi-tenant provider on SES grows into; $50 per endpoint per month |

No project found combines serverless AWS storage with JMAP, sealing or a real client protocol [V2]. Kin's
serverless mode would be new ground, which argues for building it after the box and cluster are proven.

### 10.2 One codebase in several hosting modes

| Product | Modes | What happened | Lesson |
|---|---|---|---|
| **Stalwart** (mail server, Rust) | One binary; storage backends RocksDB, FoundationDB, PostgreSQL, MySQL, SQLite, S3-compatible, Azure, Redis; cluster coordination "peer-to-peer ... or with Kafka, Redpanda, NATS or Redis", plus Zenoh in the source tree **[V]** (`scratch-storage/stalwart-src/README.md`, source paths) | No serverless mode. Its data layout changed twice in 17 months with forced migrations (`storage.md` decision 1) **[V]** | Box and cluster from one binary is proven for mail. A matrix of storage engines is expensive; Kin keeps one SQL store plus a DSQL-compatible subset |
| **Grafana Loki** | One binary with `-target`: monolithic (`-target=all`), "simple scalable" (read, write, backend), microservices | "Simple Scalable Deployment (SSD) mode is being deprecated and will be removed with the Loki 4.0 release" **[V]** | The middle mode is the one that dies. Keep two process shapes: everything in one process, or one role per process |
| **Grafana Mimir** | Monolithic (`-target=all`, horizontally scalable) and microservices **[V]** | The read-write middle mode is no longer listed among deployment modes **[V]** (it was earlier [R]) | Same |
| **AWS Lambda Web Adapter** | "The same docker image can run on AWS Lambda, Amazon EC2, AWS Fargate, and local computers" **[V]** | Now a binary and layer only; AWS steers Node.js users to Web Functions **[V]** | Kin's plain-listener mode is exactly what such adapters need; keep it first-class |
| **Nextcloud** | All-in-One, manual, archive, web installer, snap, Helm, community images (`inspiration.md` 5.4) | Support burden grows with each packaging (`inspiration.md`) | Modes are configuration of one image, not separate packagings |
| **Mailcow, HEY** | One supported mode each (`inspiration.md` 5.4) | | A single good mode beats several weak ones; Kin's first release is the box |

What the survivors share [I]: one artifact; modes chosen by configuration; the all-in-one shape kept for
small installs and the demo; scale-out as "the same binary with fewer roles per process"; platform-specific
entry points as thin adapters, never forks of the logic.

---

## 11. Decisions

| # | Decision | Recommendation | Strongest alternative | Why it loses | Confidence |
|---|---|---|---|---|---|
| H1 | Which modes | Box, cluster, AWS hybrid (serverless core with a mail edge), AWS full serverless (SES inbound), Azure Container Apps. DigitalOcean: box and cluster only | Serverless as *the* deployment, as the owner's remark suggests | Mail needs a listener on every cloud but AWS, the box is cheaper for any deployment in daily use unless the database is DSQL, and the box is also the demo image (8, 18) | high |
| H2 | Build order | Box, cluster, AWS hybrid, AWS full serverless, Azure Container Apps (8.7) | Serverless first | Every port then needs two adapters before the first one works; the cluster forces the same stateless rules at lower risk | high |
| H3 | Artifact | One workspace, one binary `kin`, adapters chosen by configuration, roles chosen per process; one image with every adapter, one smaller Lambda zip from the same commit (9.3) | Separate binaries per platform | Two entry points drift; the image could not be the Lambda container image | high |
| H4 | Lambda form factor | Event Functions, on demand, arm64, `provided.al2023`, zip | Web Functions (multi-concurrent, active-CPU billing, native streaming) | No Rust runtime (Node.js and Python only) **[V]**; revisit when AWS adds one: Kin's plain-listener mode would run there unchanged | high |
| H5 | HTTP adapter on Lambda | `lambda_http` with `run_with_streaming_response` serving the `axum` router | Lambda Web Adapter with the unmodified image | An extra process and a layer to pin, a larger cold start and a container image to copy into ECR; keep it as the documented fallback | medium |
| H6 | Front door on AWS | CloudFront with an S3 origin for the web client and a function URL origin (`NONE` auth, plus a secret header that CloudFront adds and Kin checks) for the API; flat-rate plan when traffic warrants | (a) Origin access control with `AWS_IAM` auth. (b) API Gateway REST (streaming, $3.50 per million) or HTTP API ($1.00 per million, no streaming) | (a) CloudFront replaces the client's `Authorization` header and every POST must carry a body hash **[V]**, which breaks bearer-token JMAP and every third-party client. (b) A per-request price and, for HTTP APIs, a 30 s limit and no streaming, without features Kin needs; CloudFront is needed for the web client anyway | medium |
| H7 | Push in box and cluster | One hub, two transports (`realtime.md` D8): JMAP over WebSocket (RFC 8887) on the session cookie when advertised, and the JMAP event source read with `fetch` as the baseline and fallback; ping every 25 s; per-mode stream cap; `Last-Event-ID` = account modseq (`client.md` decision 6) | SSE only | Open documents exchange edits and cursors both ways several times a second, which a socket carries better (`realtime.md`); SSE stays because it is JMAP's baseline and passes every edge except Front Door (4.4), and WebSocket because Front Door carries it | high |
| H8 | Push in serverless | AppSync Events channel per account, plus Web Push, plus `closeafter=state` SSE for standard JMAP clients (4.6) | API Gateway WebSocket carrying RFC 8887 | Needs a connection registry and a POST per connection, 2-hour connections, 10-minute idle timeout, and cannot be tested end to end in the AWS Emulator today **[V]** | medium |
| H9 | Holding SSE in Lambda | Never longer than `KIN_SSE_MAX_SECONDS` (300 s); prefer `closeafter=state` | Long streams now that functions run 30 minutes | $1.44 per user-month, a concurrency slot per user, billed after the client leaves **[V]** | high |
| H10 | Web Push | Every mode, for user-visible notifications only; payload is a sealed summary the service worker decrypts [I] | Silent "resync" pushes | Chrome and Edge reject `userVisibleOnly: false` **[V]** | high |
| H11 | Inbound mail in AWS serverless | The edge (`kin --roles smtp-in`, $7.36 a month) by default; SES receiving as the zero-idle option | SES receiving only | Costs more from about 74 users; locks customer MX records to SES; no refusal in session and no sealing before 250 (6.4, 6.5, 6.8) | high |
| H12 | SES receiving pipeline | One catch-all rule set; S3 action into an unversioned, SSE-KMS bucket with a 1-day lifecycle; S3 event to SQS to the ingest function; drop unknown recipients, never bounce; delete the raw object after sealing (6.1) | The rule's Lambda action straight to the function | No dead-letter queue or batching, and ingest fails while the database is waking | medium |
| H13 | Outbound in AWS serverless | SES v2 API; Kin's DKIM signature leaves out Message-ID, Date, Return-Path and Bounces-To; SES's message id stored for threading (6.7) | Direct delivery from the edge | Needs AWS to lift the port-25 block, which it often refuses for new accounts (`cloud.md` 2.1) | high |
| H14 | Serverless database | Aurora DSQL, with Kin's SQL written to the subset of 7.4; Aurora express configuration as the fallback | Aurora Serverless v2 with auto-pause as the default | Inbound mail, jobs and warm connections keep it awake ($18 to $44 a month) and its resume takes 15 to 30 s **[V]** | medium |
| H15 | Store abstraction | Postgres in box and cluster; repository traits per aggregate with in-memory fakes; `SKIP LOCKED` and `NOTIFY` only inside adapters; the nine rules of 7.4 | A key-value abstraction able to target DynamoDB or Cosmos DB | Rebuilds indexes, counters and transactions by hand (`storage.md` decision 1); DSQL removes the idle-cost reason for it | medium |
| H16 | Azure | The box image on Container Apps with TCP ingress in a VNet environment; Postgres Flexible Server; outbound through SES or another relay | Functions Flex with a Rust custom handler | A proxying host with a 230 s response limit and one app per plan **[V]**; ACS Email is retiring **[V]** | medium |
| H17 | DigitalOcean | Box and cluster only | App Platform plus Functions plus an edge Droplet | No Rust functions, 1 MB results, no SMTP, scale-to-zero in private preview; costs more than the box (8.5) | high |
| H18 | Uploads and downloads | Presigned PUT and redirected GET in every mode; `maxSizeUpload` 6 MB plus chunked blobs in serverless mode (9.2) | Proxy through the HTTP function | 6 MB Lambda bodies and 2 MB/s streaming beyond 6 MB **[V]** | high |
| H19 | CI | AWS Emulator in embedded mode for Rust adapter tests; floci or MiniStack as a Docker service; Azurite; a DSQL lint plus a scheduled run on a real cluster; `cargo lambda watch` for the runtime loop (9.4) | LocalStack | Requires an account and token since March 2026; free only for non-commercial open-source projects not owned by a company **[V]** | medium |
| H20 | Browser sessions in serverless mode (`client.md` 8.5 left it here) | The same `sessions` table in every mode; the cookie is an opaque id; Kith tokens sealed in the row; revocation deletes the row | A sealed stateless cookie carrying the tokens | Refresh-token rotation must rewrite the cookie atomically across concurrent requests, revocation needs server state anyway, and the tokens push the cookie towards its 4 KB limit [R]; one indexed read per request costs far less than any of that [I] | medium-high |

---

## 12. Risks

| # | Risk | Effect | Mitigation |
|---|---|---|---|
| K1 | **The Kith hub is single-instance and file-backed** (`hub.sqlite`, JSON key files; `cloud.md` section 1, finding 7, and its risk K1) | Cluster and serverless modes have nowhere to run sign-in; "full serverless" still needs one always-on process | Run the hub on the edge (8.6) or a small box until Kith stores its state in Postgres or DSQL; raise it with the Kith roadmap (`kith.md` 9.2) |
| K2 | Kin's SQL does not fit DSQL as well as assumed (hot per-account modseq rows under optimistic concurrency, big moves beyond 3,000 rows, and `storage.md` decision 21's row-level security with a `SET LOCAL` tenant variable, which the DSQL pages I read neither list nor exclude) | Serverless mode falls back to Aurora and its $18 to $44 floor | The 7.4 lint from the first migration; a scheduled DSQL run; chunked bulk operations (JMAP `/set` results are per object, so chunking is allowed) [I] |
| K3 | Denial of wallet: spam accepted and billed by SES, request floods on Lambda, wake-ups of a paused Aurora ("A connection attempt that doesn't include valid credentials still causes the DB instance to resume" **[V]**) | Bills grow with attack traffic | Reserved concurrency per function; CloudFront flat-rate plan (no overages, blocked requests not billed **[V]**); SES IP filters (blocked in session, free **[V]**); budgets and alarms; the edge for inbound |
| K4 | New AWS accounts get "reduced concurrency and memory quotas" **[V]** | The first serverless deployment throttles | Document the quota request in the install guide; reserved concurrency for `kin-http` |
| K5 | SES rewrites Message-ID **[V]** | Broken DKIM if signed; replies that do not thread; `client.md`'s retry-by-Message-ID fails | Signing profile per transport (6.7); store the SES id; server-side idempotency keys (9.2) |
| K6 | MX records pointing at SES | Customers must edit DNS to leave the mode | Prefer the edge; if SES is chosen, say so at domain setup |
| K7 | The function URL has `NONE` auth (H6), so anyone who learns its host name can invoke it directly | Cost and load outside CloudFront's protections | Reject requests without the secret header in the first microseconds; reserved concurrency; rotate the secret; a Lambda Web Function origin would allow proper origin access control when Rust is supported there **[V]** (the CloudFront page points Web Functions to a separate OAC configuration) |
| K8 | Azure Container Apps details unverified: TCP scale-from-zero, and that its 240 s limit is only an idle timeout for streams | Mail or push breaks on Azure | Minimum one replica; 25 s pings; test both before publishing the module |
| K9 | The managed push services differ (AppSync Events protocol, Web PubSub protocol, API Gateway frames) | A third push client in the web client | One push port in the client engine with three small transports; standard JMAP clients keep the event source |
| K10 | Emulator fidelity: AWS Emulator gaps (WebSocket end to end), telemetry on by default, a 100 GB build tree **[V]** | False passes or slow CI | Pin a release; `EMULATOR_TELEMETRY=off`; cache; a scheduled run against real AWS |
| K11 | AWS Web Functions gains a Rust runtime | Pressure to move from Event Functions | A positive risk: the plain-listener mode already fits (H4) |
| K12 | Cost model assumptions (1,000 inbound messages and 15,000 API requests per user-month, 0.05 DPU per statement) are guesses | Every serverless number moves | All inputs are in `costs.py`; measure them in the box before choosing a serverless database |
| K13 | ACS retirement and ACS-only features on Azure | An Azure relay chosen today must be replaced by 2028 **[V]** | Default to SES or a third-party relay over 587; keep the relay a configuration value |

## 13. Questions only the owner can answer

1. **Is Kin primarily self-hosted, or also a hosted multi-tenant service run by the owner on AWS?** The answer
   decides whether steps 3 and 4 of the build order matter in the first year (`mail.md` 11.2 asks the same).
2. **May the zero-idle mode use SES as a plaintext processor of inbound mail**, stated in the admin console? If
   not, the AWS serverless mode always includes the $7.36 edge.
3. **Is an AWS-only serverless mode acceptable** (SES, AppSync Events, DSQL have no equivalents on Azure or
   DigitalOcean)? The alternative is no serverless mode at all on the other two.
4. **May every Kin SQL statement be held to the DSQL-compatible subset from the first migration** (no triggers,
   no PL/pgSQL, retry on 40001, bounded transactions)? It costs little now and is what keeps a cheap serverless
   database possible.
5. **Should the Kith hub move its state into Postgres** so that it can run stateless in the cluster and on Lambda
   (K1)?
6. **Is the Kin project owned by a company?** It decides LocalStack's free open-source licence; with the AWS
   Emulator and floci it is not required.
7. **Is an Azure Container Apps module wanted**, or are VMs enough on Azure?

---


## 14. Where this report agrees or disagrees with the sibling reports

| Report | Agreement | Difference, and why |
|---|---|---|
| `cloud.md` | Roles in one binary (`kin serve --roles ...`), the single-VM default, relays by default, "do not build a serverless layout for the first release", keepalive at most every 30 s | (1) It lists **ACS Email** as an Azure relay; ACS was announced for retirement on 23 Sep 2026 and ACS Email "only supports outbound emails" **[V]**, so SES or another relay over 587 should be the Azure default. (2) It gives Cloudflare's timeout as a fixed 100 s; Cloudflare's connection-limits page now gives a 125 s Proxy Read Timeout, configurable on Enterprise up to 6,000 s **[V]**. (3) It suggests serverless push over API Gateway WebSocket; I recommend AppSync Events (4.6), medium confidence. (4) It defers the serverless design here: the hybrid with an edge is this report's addition |
| `collab.md` | D18 (revised): stateless relay, Postgres assigns order, the HTTP binding (`POST` plus SSE resumed by sequence number) first and the WebSocket binding second, the bus carrying hints only | It leaves the serverless fan-out service to `realtime.md` and this report: AppSync Events (4.6), whose 240 KB messages carry most sealed records **[V]** |
| `client.md` | Decision 6 (RFC 8887 WebSocket on the session cookie when advertised, otherwise POST plus the event source read with `fetch`); decision 12 (backend-for-frontend cookie); one engine per profile; retries need idempotency | Its decision 6 cites `cloud.md`'s API Gateway WebSocket for serverless; this report and `realtime.md` (D10) prefer AppSync Events, which needs a short-lived edge ticket minted by Kin's API because the cookie cannot reach the edge's host (4.3). Its 8.5 leaves the serverless session store to this report: database rows (H20). Finding a sent message by its own Message-ID fails behind SES, which rewrites it **[V]** |
| `mail.md` | Three explicit mail modes (sandbox, relay, direct), D11, D16, D21 | Two more intake paths: `ses` (provider receives) and `edge`. In `ses`, D11 cannot hold (6.4) and D16's "never touch customer DNS again" fails because the MX must name SES (6.5). The DKIM signing profile must leave out Message-ID and Date when relaying through SES (6.7) |
| `e2ee.md` | D3 (seal, then answer 250) and D25 (bus and push carry ids and state strings only) | D3 holds in box, cluster, edge and Container Apps; it cannot hold with SES receiving (6.4). Nothing else changes |
| Storage draft and `storage.md` | Postgres plus object storage; `NOTIFY` as a hint; `SKIP LOCKED` queues; no conditional writes required in version 1 | Those Postgres features stay inside adapters, and the schema keeps to the DSQL-compatible subset (7.4) so the serverless mode can use DSQL |
| `realtime.md` | D1 (the bus carries doorbells only), D2 and D3 (in-process broadcast on a box, batched Postgres `NOTIFY` plus a sweep in a cluster), D10 (AppSync Events on AWS), D11 (no Web PubSub in v1 on Azure), D15 (25 s heartbeats) | Its hybrid mode lets the always-on box hold the client connections, with functions ringing its doorbell; this report's hybrid keeps AppSync Events and a mail-only edge. Both work: holding sockets on the edge saves AppSync's few dollars and adds a public HTTPS listener and its patching to the edge [I] |
| `storage.md` | Decision 19 (SQL that survives poolers and serverless hosts: one transaction per unit of work, no `LISTEN`, advisory locks, `PREPARE`, temporary tables or `nextval` in handlers) | It does not consider DSQL; 7.4 adds the DSQL subset (no triggers or PL/pgSQL, retry on 40001, bounded transactions) on top of decision 19 |
| `jmap.md` | The event-source checklist (4.10) and WebSocket notes (4.13) | `closeafter=state` exists for buffering proxies per the RFC; this report also uses it as a long poll for request-scoped compute |
| `product.md` | One image, `demo` and `serve`, port 8080, the setup wizard | A second artifact from the same commit: the Lambda zip (9.3). It is not a second image |
| `ecosystem.md` | Adapters as cargo features off by default; a static musl binary; `slim` and `aio` images; `lambda_runtime` and `lambda_http` versions | Its images replace `conventions.md`'s single distroless/cc image; this report only asks that published images carry every supported mode's features and that the Lambda zip be the same binary (9.3) |
| `conventions.md` | `kin-core` traits with in-memory fakes, `kin-server` adapters, `KIN_*` and `KIN_*_FILE` settings, distroless image | None; the distroless image can also be a Lambda container image because `lambda_runtime` speaks the Runtime API itself [I] |
| `inspiration.md` | "Keep one binary whose modes are configuration ..., not separate packagings" (5.4) | None |

## 15. Sources and verification

AWS (all **[V]**, read today, most from `scratch-hosting/txt/`, `dl/`, `txt2/`, `agent-prior/raw/aws/` and
`agent-db/`):

- Lambda: "Announcing 30-minute timeout for on-demand AWS Lambda Event Functions", AWS Compute Blog, 19 Nov
  2026; "AWS Lambda now supports 90-minute function timeout on Lambda Managed Instances", What's New, 9 Sep 2026;
  "Announcing AWS Lambda Web Functions", AWS News Blog, 12 Oct 2026, and What's New of the same day; "Announcing
  Lambda MicroVMs", AWS Compute Blog, 10 Jul 2026; durable functions What's New, 2 Dec 2025; response streaming
  200 MB, 31 Jul 2025, and all-Regions, 7 Apr 2026; Rust GA, 14 Nov 2025; Managed Instances Rust, 13 Mar 2026; INIT
  billing, 29 Apr 2025. Developer guide pages: quotas (`gettingstarted-limits.html`), timeout configuration,
  function URLs and their invocation and streaming pages, response streaming, Rust (handler, HTTP events,
  packaging), Managed Instances and its Rust page, tenant isolation, durable functions and supported runtimes,
  Web Functions (overview, runtimes, configuration, creation), runtimes. Pricing page (Event Functions, Managed
  Instances, durable, MicroVMs, Web Functions tabs).
- API Gateway: What's New "Amazon API Gateway now supports response streaming for REST APIs", 19 Nov 2025;
  `response-transfer-mode.html`, `response-transfer-mode-lambda.html`; WebSocket quotas (realtime scratch).
- SES: `receiving-email.html`, `receiving-email-concepts.html`, `receiving-email-action-s3.html`,
  `receiving-email-action-lambda.html`, `receiving-email-notifications-contents.html`, `quotas.html`,
  `regions.html`, General Reference SES endpoints, `API_ReceiptRule.html`, Mail Manager (`eb.html`,
  `eb-ingress.html`, `eb-rules.html`), `header-fields.html`, `send-email-authentication-dkim-manual.html`, pricing
  page.
- Aurora and DSQL: auto-pause, capacity, express configuration and What's New (25 Mar 2026), 12-ACU scaling
  What's New (5 Aug 2026), IAM authentication, RDS Proxy pricing, DSQL quotas, concurrency control, migration and
  unsupported features, DPU examples, pricing; price-list files for Aurora storage and DSQL.
- CloudFront: origin settings (`DownloadDistValuesOrigin.html`), flat-rate plans (`PricingPlanManager` plans
  page), WebSocket page, origin access control for Lambda function URLs
  (`private-content-restricting-access-to-lambda.html`).
- Price-list API files saved today by the cloud and realtime agents: EC2 (us-east-1), API Gateway, AppSync, IoT
  Core, EventBridge, SNS, SQS, DynamoDB, Lambda.
- WorkMail end of support and the 31 Mar 2026 service-availability post.
- Terraform AWS provider CHANGELOG.md (6.64.0 to 6.74.0 unreleased), fetched from GitHub raw today.

Azure (**[V]**, `scratch-hosting/agent-azure/` and `scratch-realtime/dl/`): Functions Flex Consumption plan,
scale and timeouts, custom handlers, Node.js HTTP streams; Container Apps ingress, scaling, billing, Express;
Web PubSub billing and overview; Front Door WebSocket (the SSE sentence), troubleshooting and FAQ; Application
Gateway SSE, HTTP settings, buffers, FAQ; PostgreSQL stop; HorizonDB overview and release notes; Cosmos DB
serverless and for PostgreSQL; ACS quota page (outbound only) and the ACS retirement guide (updated 20 Nov 2026);
Microsoft Q&A 5815310 (inbound email); Azure Retail Prices API files for Functions, Container Apps, Web PubSub,
SignalR, Service Bus, Event Grid, Blob, Queues, Key Vault, Cosmos DB, HorizonDB, Front Door, SQL serverless;
GitHub issues `microsoft/azure-container-apps` 763, 1504, 1856.

DigitalOcean (**[V]**, `agent-docf/`): Functions limits, runtimes, pricing; App Platform limits, scale to zero,
edge settings; load balancer management and features; MicroVMs index, networking, limits, pricing; community
question on SSE (2023).

Cloudflare, Fly.io, Google (**[V]**): Cloudflare Workers limits and pricing, Durable Objects pricing, R2, D1,
Queues, Hyperdrive, Containers pricing and FAQ, Spectrum protocols per plan, Email Service pricing and limits,
connection limits and error 524; Fly.io autostop and pricing; Cloud Run request timeout, WebSockets and pricing
pages.

Other primary sources (**[V]**): RFC 8620 (`rfc/rfc8620.txt`); MDN `PushManager.subscribe`; Electric HTTP API
(`electric.ax/docs/api/http`); IETF datatracker API for the Braid drafts; crates.io records (`lambda_runtime`,
`lambda_http`, `aws_lambda_events`, `cargo-lambda`, `aws-durable-execution-sdk`, `aurora-dsql-sqlx-connector`,
`aws-sdk-*`, `axum`, `reqwest`, `sqlx`, `object_store`, `opendal`, `wasm-streams`, `gloo-net`,
`eventsource-stream`, `web-push-native`, `worker`, `azure_*`, `slatedb`, `libsql`, `turso`); GitHub repositories
`aws/aws-lambda-web-adapter` (README, Cargo.toml, releases), `aws/aws-lambda-rust-runtime` releases, `aws/aws-emulator`
(README, licence, releases, issue tree, user guide), LocalStack licensing, pricing and single-image post (5 Mar
2026), README files of floci, MiniStack, fakecloud, kumo, Azurite and the Azure emulators, `maxday/lambda-perf`
dataset (generated 2026-11-22), `lambdabench.dev` pages and data; GitHub API records for the prior-art
repositories of 10.1; Stalwart README and source tree (storage scratch); Grafana Loki and Mimir deployment-mode
pages.

Recalled, not checked today **[R]**: the six-connection browser limit and the HTML Standard's note on it;
`EventSource` header restrictions; Web Push payload size and the free push services; Safari's visible-notification
rule; ALB buffering for Lambda targets; API Gateway HTTP API's 30 s limit; SQS's 15-minute delay and 14-day
retention; DynamoDB item and transaction limits; ACM pricing; RFC 2181 §10.3; the Rust SDK lacking an S3
encryption client; Lambda's ECR-only image source; Mimir's former read-write mode.

---

## 16. The mode matrix

| | (a) Box | (b) Cluster | (c) AWS full serverless | (f) AWS hybrid | (d) Azure Container Apps | (e) DigitalOcean |
|---|---|---|---|---|---|---|
| Clouds | All three | All three | AWS | AWS (the idea also fits Azure as (d)) | Azure | Box and cluster only |
| Compute | One VM, one container | N VMs or containers, same image | Lambda Event Functions (arm64) | Lambda + one `t4g.nano` edge | One container app, minimum one replica | Droplets |
| Database | Postgres in the compose file | Managed Postgres | DSQL (or Aurora express) | DSQL (or Aurora express) | Postgres Flexible Server | Managed Postgres in cluster |
| Blobs | Directory or bucket | Bucket | S3, presigned | S3, presigned | Blob Storage, SAS | Spaces |
| Kith hub (sign-in) | In-process or a sidecar container | Blocked until the hub keeps its state in a database (K1) | Needs an always-on host until then; not in the costs below (K1) | Can run on the edge until then (K1) | Sidecar container | As (a) and (b) |
| Bus | In-process | Postgres `NOTIFY` (NATS, AMQP, SNS+SQS optional) | Publish-only | Publish-only | In-process | As (a) and (b) |
| Push | Hub: WebSocket and SSE, + Web Push | Same hub per instance | AppSync Events + Web Push + short SSE | same as (c) | Hub: WebSocket and SSE, + Web Push | As (a) and (b) |
| Inbound mail | SMTP listener | SMTP on every instance | SES → S3 → SQS → Lambda | Edge SMTP listener | SMTP via TCP ingress | As (a) and (b) |
| Outbound mail | Relay, or direct where allowed | Same | SES API | SES API, or direct from the edge if AWS lifts the block | Relay over 587 | Relay on 2587 or HTTPS |
| Jobs | Postgres queue + ticker | Same | SQS + EventBridge Scheduler | Same | Postgres queue + ticker | As (a) and (b) |
| TLS | In-process ACME | In-process ACME, shared store | ACM on CloudFront | Same; ACME on the edge for SMTP | Managed certificates or ACME | As (a) and (b) |
| Idle cost (AWS unless noted) | $18.31 (DO $17, Azure $21) | $76 (DO $56, Azure $68) | **$1.50** | $8.86 | about $24 | $17 / $56 |
| 1,000 users | about $152 | about $223 | about $265 | **about $140** | about $270 | about $191 (cluster) |
| Cold start | None | None | 250 to 450 ms (Lambda); 15 to 30 s with paused Aurora | Edge none; rest as (c) | None | None |
| SMTP submission, IMAP | Yes | Yes | **No** | Yes, on the edge | Yes | Yes |
| Refusal in session, seal before 250 | Yes | Yes | **No** | Yes | Yes | Yes |
| Long SSE streams | Yes (1 h cap) | Yes | No (300 s cap; managed socket instead) | No, as (c) | Yes (1 h cap) | Yes |
| Collaboration latency | In-process fan-out | One bus hop | Managed socket hop [I] | as (c) | In-process | As (a) and (b) |
| Largest upload from a standard JMAP client | Configured limit | Same | 6 MB per request (chunked blobs for more) | Same | Configured limit | As (a) and (b) |
| Operator patches | OS, Docker, image, Postgres | OS, Docker, image | Kin only | Kin + one small VM | Image only | As (a) and (b) |
| Exposed | 25, 465, 443, 80 | Balancer ports | CloudFront, the function URL, SES MX, AppSync, Aurora gateway if used | (c) + edge port 25 (465, 993 optional) | Ingress ports | As (a) and (b) |
| Terraform resources [I] | 15 to 25 | 35 to 60 | 60 to 100 | 70 to 110 | 25 to 40 | 15 to 60 |
| Build step | 1 | 2 | 4 | 3 | 5 | 1 and 2 |

---

## 17. Adapter interfaces, as Rust trait sketches

Shapes, not compiled code [I]. Ports live in `kin-core::ports`; adapters in `kin-server::adapters::{box_, pg,
aws, azure, smtp, lambda}`. Boxed futures keep the traits object-safe, so the binary can hold
`Arc<dyn Port>` chosen at start-up from configuration.

```rust
//! kin-core/src/ports.rs — every dependency of the domain on a platform.
use std::{future::Future, net::IpAddr, ops::Range, pin::Pin, sync::Arc, time::Duration};
use bytes::Bytes;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, PortError>> + Send + 'a>>;
pub type BoxStream<'a, T> = Pin<Box<dyn futures_core::Stream<Item = Result<T, PortError>> + Send + 'a>>;

#[derive(Debug, thiserror::Error)]
pub enum PortError {
    #[error("try again later")]
    Transient { retry_after: Option<Duration> },
    /// Optimistic-concurrency conflict (SQLSTATE 40001 on DSQL and Postgres, HTTP 412 on a bucket).
    /// The caller re-runs the whole unit of work, which must be idempotent.
    #[error("conflict")]
    Conflict,
    #[error("not found")]
    NotFound,
    /// The adapter in this mode cannot do it (for example `Bus::subscribe` on Lambda).
    #[error("not supported in this hosting mode")]
    Unsupported,
    #[error("permanent failure: {0}")]
    Permanent(&'static str),
}

/// Cooperative shutdown (SIGTERM, Lambda SHUTDOWN, Container Apps scale-in).
#[derive(Clone)]
pub struct Shutdown(pub tokio_util::sync::CancellationToken);

// ───────────────────────── HTTP edge ─────────────────────────
/// The whole API (JMAP, GraphQL, collab relay, admin, web client in the box) is one `axum::Router`.
/// An edge adapter only decides how requests reach it.
pub trait HttpEdge: Send + 'static {
    fn serve(self: Box<Self>, app: axum::Router, shutdown: Shutdown) -> BoxFut<'static, ()>;
}
// TcpEdge   { listen, tls: Arc<dyn Certificates>, proxy_protocol: bool }   box, cluster, edge
// PlainEdge { listen }            behind Container Apps ingress, Lambda Web Adapter, (later) Web Functions
// LambdaEdge                      lambda_http::run_with_streaming_response(app)

// ───────────────────────── inbound mail ─────────────────────────
pub struct Envelope { pub mail_from: Option<String>, pub rcpt_to: Vec<String>, pub helo: String }

pub struct TransportFacts {
    pub client_ip: IpAddr,
    pub tls: Option<TlsFacts>,
    pub received_at: Timestamp,
    /// True when a provider already answered 250 (SES): every refusal becomes a silent drop.
    pub already_accepted: bool,
    /// SES's SPF/DKIM/DMARC/spam/virus verdicts, kept for diagnostics; Kin re-evaluates.
    pub provider_verdicts: Option<ProviderVerdicts>,
}

pub enum RawMessage { Inline(Bytes), Object { key: ObjectKey, size: u64 } }

pub struct InboundMessage {
    /// SMTP queue id plus digest, or the SES message id: makes redelivery harmless.
    pub idempotency_key: String,
    pub envelope: Envelope,
    pub facts: TransportFacts,
    pub raw: RawMessage,
}

pub enum RcptVerdict { Accept, Refuse(SmtpReply) }
pub enum Disposition { Accepted, Refused(SmtpReply), Quarantined, Dropped }

/// Domain side of intake: authenticate, classify, run ingest rules, seal to the epoch inbound key,
/// write, notify (mail.md section 4, e2ee.md D3). Knows nothing about the transport.
pub trait Ingest: Send + Sync {
    /// Called during RCPT TO by sources that can still refuse.
    fn check_recipient<'a>(&'a self, rcpt: &'a str, facts: &'a TransportFacts) -> BoxFut<'a, RcptVerdict>;
    /// Runs before the final 250 when `facts.already_accepted` is false.
    fn deliver(&self, msg: InboundMessage) -> BoxFut<'_, Disposition>;
}

/// Transport side: `SmtpListener` (box, cluster, edge, Container Apps) or `SesS3Source`
/// (an SQS batch of S3 notifications on Lambda).
pub trait InboundSource: Send {
    fn run(self: Box<Self>, ingest: Arc<dyn Ingest>, shutdown: Shutdown) -> BoxFut<'static, ()>;
}

// ───────────────────────── outbound mail ─────────────────────────
pub struct OutboundCaps {
    /// SES: false (it rewrites Message-ID), so the DKIM signer leaves Message-ID and Date out of h=.
    pub preserves_message_id: bool,
    /// Direct SMTP only: needed for DKIM2's sign-at-exit rule (mail.md D7).
    pub signs_at_exit: bool,
    pub enforces_dane_and_mta_sts: bool,
    pub retries_itself: bool,
    pub max_message_bytes: u64,
}

pub struct OutboundMessage {
    pub idempotency_key: String,
    pub tenant: TenantId,
    pub envelope: Envelope,
    pub raw: RawMessage,
}

pub enum SubmitOutcome {
    Delivered { remote_host: String },
    AcceptedByProvider { provider_message_id: String }, // SES: store it for threading
    TempFail { retry_after: Duration },
    PermFail(SmtpReply),
}

pub trait OutboundTransport: Send + Sync {
    fn caps(&self) -> OutboundCaps;
    fn submit(&self, msg: OutboundMessage) -> BoxFut<'_, SubmitOutcome>;
}
// DirectSmtp, Smarthost { url }, SesApi { region }, SandboxCapture

// ───────────────────────── background work ─────────────────────────
pub struct Job {
    pub kind: JobKind,
    /// Deduplicates enqueues and makes re-runs harmless.
    pub key: String,
    pub payload: Bytes, // deterministic CBOR (`storage.md` decision 3)
    pub not_before: Option<Timestamp>,
    pub attempt: u32,
    pub max_attempts: u32,
}

pub enum JobResult { Done, Retry { after: Duration }, Failed(&'static str) }

pub trait JobQueue: Send + Sync {
    /// Postgres: an insert with ON CONFLICT DO NOTHING. SQS: a send with the key in an attribute;
    /// `not_before` beyond 15 minutes becomes an EventBridge Scheduler one-time schedule.
    fn enqueue(&self, job: Job) -> BoxFut<'_, ()>;
    /// Recurring work (reports, retention, certificate renewal): an in-process ticker in the box,
    /// a Scheduler rule on AWS, a Container Apps job on Azure.
    fn ensure_schedule(&self, kind: JobKind, cron: &'static str) -> BoxFut<'_, ()>;
}

/// Pull-style queues (Postgres with SKIP LOCKED). Push-style platforms (an SQS event-source mapping)
/// call `JobHandler` directly and report partial batch failures instead.
pub trait JobLease: JobQueue {
    fn lease(&self, kinds: &[JobKind], max: usize, ttl: Duration) -> BoxFut<'_, Vec<LeasedJob>>;
    fn finish(&self, job: LeasedJob, result: JobResult) -> BoxFut<'_, ()>;
}

pub trait JobHandler: Send + Sync {
    fn handle<'a>(&'a self, job: &'a Job) -> BoxFut<'a, JobResult>;
}

// ───────────────────────── bus and push ─────────────────────────
/// The only thing that crosses a bus or a push service: ids and state, never content or keys (e2ee.md D25).
#[derive(Clone, Copy, Debug)]
pub struct ChangeHint { pub account: AccountId, pub modseq: u64, pub types: TypeMask }

pub trait Bus: Send + Sync {
    fn publish(&self, hint: ChangeHint) -> BoxFut<'_, ()>;
    /// In-process and Postgres NOTIFY adapters; serverless adapters return `PortError::Unsupported`.
    fn subscribe(&self) -> BoxFut<'_, BoxStream<'static, ChangeHint>>;
}

pub enum PushTarget { Account(AccountId), Document(DocId), WebPush(PushSubscriptionId) }
pub enum PushPayload { State(ChangeHint), Notification(SealedSummary), Ephemeral(Bytes) }

pub trait PushChannel: Send + Sync {
    /// The capability advertised in the JMAP session (event source, RFC 8887, Kin's managed socket).
    fn capability(&self) -> Option<SessionCapability>;
    fn push(&self, to: PushTarget, payload: PushPayload) -> BoxFut<'_, ()>;
}
// Hub (WebSocket and SSE, fed by Bus::subscribe), WebPush (RFC 8030, 8291, 8292, RFC 9749 VAPID),
// AppSyncEvents (HTTP publish to /accounts/{id}), ApiGwWebSocket (@connections), AzureWebPubSub

// ───────────────────────── storage ─────────────────────────
pub struct ObjectMeta { pub size: u64, pub sha256: Option<[u8; 32]> }
pub enum UploadTarget { Proxy, Presigned { url: url::Url, headers: Vec<(String, String)> } }

pub trait BlobStore: Send + Sync {
    /// Keys are random object ids (`storage.md` decision 9), so a retried put is harmless.
    fn put(&self, key: &ObjectKey, body: Bytes) -> BoxFut<'_, ()>;
    /// Uses If-None-Match where the start-up probe found it; never required (`storage.md` 3.5).
    fn put_if_absent(&self, key: &ObjectKey, body: Bytes) -> BoxFut<'_, bool>;
    fn get(&self, key: &ObjectKey, range: Option<Range<u64>>) -> BoxFut<'_, BoxStream<'static, Bytes>>;
    fn head(&self, key: &ObjectKey) -> BoxFut<'_, Option<ObjectMeta>>;
    fn delete(&self, key: &ObjectKey) -> BoxFut<'_, ()>;
    /// `None` means "stream it through the server" (a local directory in the box).
    fn presign_get(&self, key: &ObjectKey, ttl: Duration) -> BoxFut<'_, Option<url::Url>>;
    fn presign_put(&self, key: &ObjectKey, size: u64, sha256: [u8; 32], ttl: Duration) -> BoxFut<'_, UploadTarget>;
}

/// Postgres or DSQL behind the same SQL (7.4). Repositories hang off a transaction.
pub enum SqlFlavour { Postgres, Dsql }

pub trait Database: Send + Sync {
    fn flavour(&self) -> SqlFlavour;
    fn begin(&self) -> BoxFut<'_, Box<dyn Transaction>>;
}

pub trait Transaction: Send {
    fn messages(&mut self) -> &mut dyn MessageRepo;
    fn mailboxes(&mut self) -> &mut dyn MailboxRepo;
    fn changes(&mut self) -> &mut dyn ChangeLog;
    /// `Err(PortError::Conflict)` means: run the whole unit again (bounded retries).
    fn commit(self: Box<Self>) -> BoxFut<'static, ()>;
}

pub trait ChangeLog: Send {
    /// `UPDATE ... RETURNING modseq` on the account row (storage.md decision 14):
    /// a row lock on Postgres, an optimistic conflict and retry on DSQL.
    fn next_modseq(&mut self, account: AccountId) -> BoxFut<'_, u64>;
    fn record(&mut self, account: AccountId, modseq: u64, change: Change) -> BoxFut<'_, ()>;
    fn since(&mut self, account: AccountId, modseq: u64, max: usize) -> BoxFut<'_, ChangePage>;
}

// ───────────────────────── configuration, secrets, certificates, time ─────────────────────────
pub trait Secrets: Send + Sync {
    /// KIN_*_FILE files, environment, SSM Parameter Store, Secrets Manager, Key Vault.
    fn get(&self, name: SecretName) -> BoxFut<'_, SecretBytes>;
}

pub trait Certificates: Send + Sync {
    /// Resolves by SNI and reloads without a restart (HTTPS, SMTP STARTTLS, MTA-STS hosts).
    fn server_config(&self) -> Arc<rustls::ServerConfig>;
    /// In-process ACME orders the names; the platform adapter (CloudFront, Container Apps) does nothing.
    fn ensure(&self, names: &[DnsName]) -> BoxFut<'_, ()>;
}

pub trait Clock: Send + Sync { fn now(&self) -> Timestamp; }
/// Re-seeded after a snapshot restore (MicroVMs, SnapStart) so ids and nonces never repeat.
pub trait Entropy: Send + Sync { fn fill(&self, out: &mut [u8]); fn reseed(&self); }
```

How the binary assembles a mode:

```rust
//! kin-server/src/main.rs (shape)
pub struct Platform {
    pub db: Arc<dyn Database>,
    pub blobs: Arc<dyn BlobStore>,
    pub jobs: Arc<dyn JobQueue>,
    pub bus: Arc<dyn Bus>,
    pub push: Vec<Arc<dyn PushChannel>>,
    pub mail_out: Arc<dyn OutboundTransport>,
    pub secrets: Arc<dyn Secrets>,
    pub certs: Arc<dyn Certificates>,
    pub clock: Arc<dyn Clock>,
}

impl Platform {
    /// KIN_MODE gives defaults; KIN_DATABASE_URL, KIN_BLOB_STORE, KIN_QUEUE, KIN_BUS, KIN_PUSH,
    /// KIN_MAIL_IN, KIN_MAIL_OUT and KIN_TLS override them. Impossible combinations fail here,
    /// before any listener opens. No network I/O: connections open lazily.
    pub fn from_env() -> Result<Self, ConfigError> { todo!() }
}

enum Command {
    /// `kin serve --roles http,smtp-in,submission,jobs,egress`: box, cluster pools, the edge.
    Serve { roles: RoleSet },
    /// `kin lambda http|ingest|jobs|push`: chosen automatically when AWS_LAMBDA_RUNTIME_API is set.
    Lambda { role: LambdaRole },
    /// `kin doctor mail`, migrations, backups and the rest of the admin commands.
    Admin(AdminCommand),
}

async fn run_lambda(role: LambdaRole, p: Arc<Platform>) -> Result<(), lambda_runtime::Error> {
    match role {
        LambdaRole::Http => lambda_http::run_with_streaming_response(kin_core::api::router(p)).await,
        LambdaRole::Ingest => {
            lambda_runtime::run(lambda_runtime::service_fn(move |ev| ingest_sqs_batch(p.clone(), ev))).await
        }
        LambdaRole::Jobs => {
            lambda_runtime::run(lambda_runtime::service_fn(move |ev| jobs_sqs_batch(p.clone(), ev))).await
        }
        LambdaRole::Push => {
            lambda_runtime::run(lambda_runtime::service_fn(move |ev| push_fanout(p.clone(), ev))).await
        }
    }
}
```

---

## 18. The cost table

Usage per active user per month [A]: 1,000 inbound messages (60 KB average, 5% above 256 KB with four chunks),
300 outbound recipients, 15,000 API requests (50 ms at 512 MB on Lambda), 2,000 background jobs, a push
connection 8 hours a day, 3,000 pushes, 2 GB of sealed blobs, 20 MB of index rows, 1 GB downloaded. DSQL at three
statements per request and 0.05 DPU per statement, 0.2 DPU per ingested message [I]. Prices as verified in
sections 3 to 6 and `cloud.md` 3. Script: `scratch-hosting/calc/costs.py`. US dollars per month. The serverless rows
exclude a host for the Kith hub, which cannot run on Lambda yet (K1); in the hybrid it can share the edge.

| Mode | Idle | 1 user | 10 users | 1,000 users | What dominates |
|---|---|---|---|---|---|
| (a) Box, AWS `t4g.small` (1,000: `t4g.large`) | 18.31 | 18.39 | 19.07 | ~152 | The VM; at 1,000: S3 $46, SES outbound $30, CloudFront Pro $15 |
| (a) Box, DigitalOcean 2 GiB + Spaces | 17.00 | ~17.03 | ~17.30 | use the cluster | The Droplet |
| (a) Box, Azure `B1ms` + address + disk | 21.16 | ~21.23 | ~21.90 | use the cluster | The VM |
| (b) Cluster, AWS (2 × `t4g.small`, NLB, RDS Multi-AZ) | 76.22 | 76.29 | 76.98 | ~223 | NLB and Multi-AZ database |
| (b) Cluster, DigitalOcean (2 Droplets, LB, Postgres without standby) | ~56 | ~56 | ~57 | ~191 | Postgres and Droplets |
| (b) Cluster, Azure (2 × `B1ms`, LB, Postgres `B1ms` without HA) | ~68 | ~68 | ~69 | ~278 | Egress ($78) and Postgres; HA adds about $250 |
| **(c) AWS full serverless, DSQL** | **1.50** | **1.72** | **3.65** | ~265 | At 1,000: SES receiving $128, S3 $46, SES outbound $30, DSQL $25 |
| (c) AWS full serverless, Aurora express | 1.60 to ~45 | 45.62 | 47.55 | ~417 | Aurora awake around the clock ($43.80 at 0.5 ACU; $175 at 2 ACU) |
| **(f) AWS hybrid (edge + serverless), DSQL** | 8.86 | 8.94 | 9.72 | **~140** | The edge $7.36; at 1,000: S3, SES outbound, DSQL, CloudFront |
| (f) AWS hybrid, Aurora express | 9 to ~53 | ~27 to ~53 | 53.62 | ~292 | Aurora |
| (d) Azure Container Apps | ~24 | ~24 | ~26 | ~270 | Postgres $16; at 1,000: egress and Postgres |

What the table says [I]:

- **Idle**: full serverless with DSQL is the only layout near zero ($1.50). Everything with a VM or a managed
  Postgres starts at $17 to $76.
- **1 to 10 users**: the hybrid with DSQL ($9 to $10) beats the box ($17 to $21); full serverless with DSQL is
  cheaper still ($2 to $4) but gives up the mail invariants of 6.4. With Aurora, serverless costs more than the
  box.
- **1,000 users**: the hybrid ($140) and the box ($152) are close; full serverless is dearer ($265) because SES
  bills every inbound message; Aurora-based serverless is the most expensive layout ($417).
- **Push**: $8.20 a month for 1,000 users on API Gateway WebSocket, $4.20 on AppSync Events, against $1,440 if
  Event Functions held SSE streams (4.6).
- **Sensitivity**: inbound volume moves (c) linearly ($0.13 per 1,000 messages); DSQL's DPU per statement is the
  least certain input; a 5× error adds about $80 a month at 1,000 users.

## 19. Build order

| Step | Mode | Product milestone it rides with | Delivers | Done when |
|---|---|---|---|---|
| 1 | **(a) Box** | M0 and M1 (`product.md` 12) | The image in `demo` and `serve`; every port with its in-process or Postgres adapter; SSE and Web Push; the sandbox, relay and direct mail modes; Terraform for one VM on each cloud (`cloud.md` 5) | `cloud.md`'s single-VM modules deploy and receive mail on all three clouds; the 9.2 rules are enforced by tests from the first commit |
| 2 | **(b) Cluster** | M2 (organizations and domains), once the Kith hub stores its state in a database (K1) | PROXY v2, Postgres `NOTIFY` bus, shared certificate store, leases for jobs, two instances behind a balancer | Killing either instance loses no mail and no push for more than one reconnect |
| 3 | **(f) AWS hybrid** | After M2; before M4 (files) makes uploads large | `kin lambda http`, `ingest` and `jobs`, SQS queue adapter, EventBridge Scheduler, SES outbound adapter with its signing profile, AppSync Events push, DSQL store with the lint of 7.4 passing, the edge role, the Lambda zip | A Terraform module creates it from nothing; idle cost under $10 measured on a real bill; the emulator suites pass in CI |
| 4 | **(c) AWS full serverless** | Any time after step 3 | The SES receiving source (6.1), rule set and bucket; console text stating SES's role | A trial deployment costs under $2 a month idle |
| 5 | **(d) Azure Container Apps** | On demand | A Terraform module for the existing image on Container Apps with TCP ingress | Mail and push verified on Azure, including the idle-timeout and scale-from-zero questions of K8 |

DigitalOcean is served by steps 1 and 2 only. The order puts the work that every mode shares first, keeps the
mail invariants in the first three modes, and leaves the two modes with real trade-offs (SES as a plaintext
receiver, Azure's unverified details) until there is a user who wants them.
