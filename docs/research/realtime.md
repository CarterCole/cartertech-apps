# Realtime fan-out for Kin: the bus, the WebSocket and SSE edge, and the hosting modes

Research date: 2026-11-22. Scope: R18 (fan-out to WebSockets through a message bus, "like aws queues
or amqp queues"), R20 (server-sent events; serverless), R21 (hosting modes), read together with R13
and R14 (sealed realtime documents), R16 (catch-up after offline), R17 (version records on the same
log), R19 (GraphQL subscriptions) and R15 (installed app, Web Push) where they touch transport.

This report was started by an earlier agent that collected crate data, a WebSocket benchmark and AWS
and Azure material and was cut off before writing; I reused that material, re-checked the claims that
decisions rest on, extended the benchmark to TLS and SSE, and wrote the report.

How to read the claims:

- **[V]** verified in this session by reading the primary source. Most sources were fetched today into
  `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-realtime/`
  (`dl/`, `gh/`, `crates/`, `aws/`, `az/`); the URL of every file is in `scripts/l1.txt` to `l4.txt`
  there, and section 12 lists them by topic. **[V hosting-scratch]** marks a primary document the
  hosting agent fetched today and I read in its scratch directory.
- **[M]** measured in this session (Appendix A).
- **[S file.md]** taken from a sibling report.
- **[R]** recalled, not re-verified today.
- **[I]** my inference or design proposal.

Prices are list prices in USD: AWS `us-east-1` from the price-list files dated 2026-09-11 to
2026-11-21, Azure `eastus` from the Retail Prices API, DigitalOcean from its documentation pages
(2026). Per-second and per-minute prices are taken over a 30-day month (43,200 minutes), daily prices
times 30, hourly prices times 730 hours (as `cloud.md` does).

Sibling reports read: `collab.md`, `client.md`, `jmap.md`, `kith.md`, `e2ee.md`, `cloud.md`,
`api.md`, `versioning.md` (10.5), `ecosystem.md` (the `sqlx` entry), `conventions.md`,
`inspiration.md`, `cryptpad.md`, and the drafts in `scratch-hosting` and `scratch-cloud`. `hosting.md`,
`offline.md` and `storage.md` did not exist when I finished; section 6 follows the mode list in the
hosting brief so that `hosting.md` can adopt or rename it.

---

## 0. Answer

**Queues are the wrong primitive for fan-out; publish/subscribe is the right one, and Kin's default
needs neither a queue nor a broker.** A work queue gives each message to one consumer: an SQS message
goes to whichever poller receives it first, and an AMQP queue with several consumers deals messages out
round-robin. Fan-out to WebSockets needs the opposite: every server instance that holds an interested
connection must see the message. On AWS that means an SNS topic feeding **one SQS queue per server
instance** (each instance creates its queue at boot, subscribes it, and deletes it at shutdown), or a
real pub/sub service (ElastiCache Valkey pub/sub, IoT Core, AppSync Events). AMQP 0.9.1 does it
natively with a **fanout or topic exchange and, per instance, one exclusive, auto-delete, server-named,
non-durable classic queue** bound to it; such a queue cannot be a quorum queue, which "cannot be
exclusive" [V RabbitMQ docs]. Both work, and both get adapters, but neither should be the default,
because in Kin the bus carries nothing that is not already in Postgres: order is assigned by the
database (a per-document sequence number, JMAP's per-account state), durability is the database's, and
catch-up after a reconnect is a read from the database. The bus is a lossy doorbell that says "subject
X has advanced to cursor N". So the default is **in-process `tokio::sync::broadcast` on a single box,
and in a cluster Postgres `NOTIFY` sent in batches by one notifier task per instance, never inside an
application transaction, plus a two-second sweep of recently changed rows that repairs anything a
doorbell missed.** Valkey pub/sub (managed on all three clouds from about $9 a month), NATS, AMQP 0.9.1
(RabbitMQ, Amazon MQ, LavinMQ) and SNS with SQS are adapters behind one `Bus` trait.

**Server-sent events are first-class, beside WebSocket.** SSE is JMAP's own push channel (RFC 8620
§7.3), it is plain HTTPS, it resumes with `Last-Event-ID`, and it is the only push a function platform
can serve. WebSocket is better for open documents, where edits and cursors flow both ways several times
a second, and it is what `client.md` (decision 6) and `collab.md` (D18) use when the server offers it.
One hub serves both transports from one subscription model and one cursor format, so a client falls
back from WebSocket to POST plus SSE without losing its place. Both must exist: Azure Front Door
"doesn't support Server-Sent Events (SSE)" [V hosting-scratch], and corporate proxies and some edges
break WebSockets.

**The owner's Lambda remark is right, and it does not make Lambda the place to hold connections.** On
2026-11-19 AWS raised the timeout of on-demand Lambda Event Functions to 30 minutes, synchronous calls
included, after allowing 90 minutes for asynchronous calls on Lambda Managed Instances on 2026-09-09;
the new Web Functions (2026-10-12) bound a streamed response at 15 minutes and run only Node.js and
Python [V hosting-scratch]. An EventSource held by an Event Function is billed for its memory every
second it is open: **$4.32 per connection-month at 128 MB on ARM, 400 times an API Gateway WebSocket
connection ($0.0108) and 1,250 times an AppSync Events connection ($0.0035)**, and every open stream
holds one unit of the account's concurrency [V prices; R the default regional quota of 1,000]. In a
serverless mode Kin's functions should publish to a managed edge after each commit and let the edge
hold the connections: **AppSync Events on AWS** (channel broadcast, 24-hour connections, OIDC or Lambda
authorizers). On Azure, Web PubSub costs $48.30 a month per 1,000-connection unit even when idle, so one
always-on Container Apps replica running Kin's own hub is cheaper; on DigitalOcean there is no managed
option and none is needed.

Section 2 classifies the traffic; 3 compares the options with prices and limits; 4 weighs routing by
document (affinity) against a bus; 5 is the Rust edge; 6 maps the interfaces onto each hosting mode; 7
is what an untrusted bus can and cannot do to sealed content; 8 is the recommendation with trait
sketches, thresholds and a cost table; 9 is testing.

---

## 1. Decisions

| # | Decision | Recommendation | Strongest alternative | Why the alternative loses | Confidence |
|---|---|---|---|---|---|
| D1 | What the bus carries | Doorbells `(subject, cursor)`; sealed bodies only where nothing else stores them (awareness). Never content in the clear, never keys (agrees with `e2ee.md` D25) | A durable bus (JetStream, quorum queues, Kafka) as the source of truth | A second source of order and retention beside Postgres; catch-up for compacted documents must come from snapshots anyway | high |
| D2 | Single box | In-process `tokio::sync::broadcast` (5.0 to 8.0 million deliveries a second here [M]) | Postgres `NOTIFY` on one box too | A database round trip for nothing | high |
| D3 | Cluster default | Postgres: one notifier task per instance sends `NOTIFY` in batches (at most one transaction per 10 ms, `synchronous_commit = off`) outside application transactions; every instance also sweeps rows changed in the last 10 s every 2 s | `NOTIFY` from a trigger or inside the write transaction | Each committing writer then takes `NOTIFY`'s global heavyweight lock, still present in PostgreSQL 19.0 [V source]: the Recall.ai outage of March 2025 | high |
| D4 | First external adapter | Valkey or Redis pub/sub, `redis` crate 1.8.2: DigitalOcean $15, ElastiCache `cache.t4g.micro` $9.34, Azure Managed Redis B0 $11.68 a month [V] | NATS core (`async-nats` 0.53.0) | No managed NATS on the three clouds; it is the better bus for self-hosters, so it comes second | medium-high |
| D5 | The owner's queues | AMQP 0.9.1 adapter (`lapin` 4.13.0) and SNS+SQS adapter (per-instance queues), after Valkey | Make AMQP or SNS+SQS the default | A service to run or pay for in every deployment, queue lifecycle per instance, higher latency than `NOTIFY` or Valkey; SNS+SQS also needs IAM rights to create and delete queues | medium |
| D6 | Kafka, Redpanda, Kinesis, EventBridge, SQS FIFO | Not for fan-out. SQS FIFO and a Postgres `FOR UPDATE SKIP LOCKED` table are right for background jobs (outbound mail, indexing) | Kafka | Consumer group per instance, partitions, $147 a month minimum on DigitalOcean, Redpanda's core is BSL [V] | high |
| D7 | Affinity | No routing by document in v1; subjects are per document so a router can be added | Consistent hashing per document (Figma, y-sweet with Plane) | A sealed relay keeps no document in memory, so affinity saves only bus traffic; no target cloud's HTTP balancer hashes on a path; needs per-instance hostnames or a proxy hop | medium-high |
| D8 | Transports | One hub, two transports. WebSocket: `jmap` (RFC 8887) for third-party clients and `kin.v1` (RFC 8887 JSON in text frames plus document frames in binary frames) for Kin's engine. SSE: the JMAP event source and `collab.md`'s document stream, with POST up | WebSocket only | JMAP's baseline is SSE; Front Door does not carry SSE but some proxies drop WebSockets; serverless can stream SSE but cannot hold sockets | high |
| D9 | WebTransport | Not in v1 | Datagrams for cursors | Every browser ships it (Safari since 26.4 [V]), but the IETF documents are still drafts (`-http3-17` on 2026-11-02 [V]) and no target cloud's HTTP balancer forwards it | high |
| D10 | Serverless edge on AWS | AppSync Events adapter | API Gateway WebSocket APIs | 3.1 times the connection price, 2-hour connection cap, no broadcast (one `@connections` POST per recipient) [V]. Build it only if RFC 8887 through a managed socket is required | medium |
| D11 | Managed edge on Azure | None in v1; Kin's hub in Container Apps with at least one replica | Azure Web PubSub | $1.61 per 1,000-connection unit per day, billed while allocated [V]: $48.30 a month before the first user | medium |
| D12 | Authorization at the edge | Kith and Cedar decide each subscription in Kin's hub; on managed edges, channel names are capabilities (HMAC of subject and access epoch); revocation = control event + epoch bump | Topic ACLs in a broker or managed service | A second policy store that cannot express share rows (`kith.md` D4, D5) | medium |
| D13 | Browsers on the bus | Never: browsers speak to Kin's hub or to a managed edge that sees only capability channels | NATS's WebSocket listener, RabbitMQ Web-MQTT or Web-STOMP | A second public protocol, internal subjects exposed, policy duplicated, and the box mode would need a broker | high |
| D14 | Slow clients | A bounded queue per connection with per-class policy (coalesce state, gap then resync for records, keep only the latest awareness per sender); close at a write deadline | Rely on library buffers | `tungstenite`'s default `max_write_buffer_size` is `usize::MAX` [V], so one slow phone could pin megabytes | high |
| D15 | Heartbeats | WebSocket ping and SSE comment every 25 s by default (at most 30 s, as `cloud.md` A17 requires), configurable upward where every hop allows it | 60 s | DigitalOcean's balancer times out idle HTTP after 60 s [V]; at a million connections the 25-s ping costs about 7 TB of egress a month, so large self-hosted deployments behind NLB should raise it | high |

---

## 2. The workload

### 2.1 Work queue against publish/subscribe, here

| | Work queue (SQS, AMQP queue with competing consumers, `SKIP LOCKED`) | Publish/subscribe (NOTIFY, Valkey pub/sub, NATS core, AMQP exchange to per-instance queues, SNS) |
|---|---|---|
| Delivery | Each message to one consumer | Each message to every subscriber |
| Typical guarantee | At least once, with acknowledgement and redelivery | At most once (NATS core, Valkey pub/sub, NOTIFY to a listener that disconnects) [V NATS, Valkey docs] |
| Right for, in Kin | Outbound mail, DSN generation, indexing jobs, webhooks to third parties, scheduled work (`cloud.md` S3, S4) | "Subject X advanced": JMAP state, document records, presence, revocations |
| AWS shape | SQS (standard or FIFO), consumed by workers or a Lambda event source | SNS topic → one SQS queue per instance (fan-out [V SNS docs]); or a pub/sub service |
| AMQP shape | One durable (quorum) queue, many consumers | Fanout or topic exchange → one exclusive, auto-delete, server-named queue per instance [V RabbitMQ docs] |

The owner's instinct about queues is right for Kin's background work and wrong for realtime fan-out.
The two must stay separate systems: a mail-delivery job must not be lost when an instance dies, while a
"something changed" hint may be lost because the client repairs it with `/changes` or by sequence
number. That split is the pattern Nextcloud's `notify_push` uses (Redis pub/sub hints, explicitly best
effort [S inspiration.md 5.4]) and that JMAP was designed for: pushes "may be lost", clients resync
[S jmap.md 4.10].

### 2.2 Traffic classes

| Class | Size | Rate | Fan-out | Delivery needed | Order | Duplicates | On loss |
|---|---|---|---|---|---|---|---|
| **JMAP `StateChange`** per account | 100 to 300 B JSON; content-free by design [S e2ee.md 6.8] | Bursts on new mail, flag changes, calendar edits; coalesce over 250 ms | The account's devices (1 to 5 typical; cap 20 sessions), plus principals with access to a shared account (a team mailbox: 5 to 50) | At most once | None needed: the state string is the cursor | Harmless | Client runs `/changes` on the next push, on reconnect, and at least every 60 s [S client.md] |
| **New-mail notification** shown to the user | Web Push payload ≤ 4 KB, encrypted per RFC 8291 [S jmap.md, e2ee.md 6.8] | Per message | Devices with a `PushSubscription` | At least once, with TTL, through the browser's or OS's push service | n/a | `Topic` header collapses repeats [S jmap.md] | None while a socket is open; Web Push covers the closed app |
| **Document records** (sealed CRDT updates) | 100 B to a few KB; about 270 B for a 50-edit batch [S collab.md 4.3.2] | ≤ 4 flushes a second per active editor [S collab.md] | Concurrent sessions on the document: 1 to 5 typical, 50 to 200 in a meeting, more for read-only public links | At most once on the bus; exactly once and in order at the client, by sequence number | Per document, assigned in Postgres under the document-head row lock [S collab.md 4.3.3] | Dropped by `seq < next` | Gap filled from Postgres by sequence number |
| **Awareness** (presence, cursors) | 192 B padded [S collab.md 4.3.7] | ≤ 5 a second per client | Same as the document | Lossy | Latest wins per sender | Harmless | The next update replaces it |
| **Catch-up** | Snapshot plus tail, or `/changes` | On every reconnect, after offline (R16) | One client | From Postgres and object storage only, never from the bus | By cursor | n/a | n/a |
| **Control** (share removed, device or session revoked, drain) | Small | Rare | The hubs that hold affected subscriptions | At least once by repetition: published, then re-checked on a timer and at reconnect | n/a | Idempotent | Bounded by the re-check interval (8.2) |
| **Background jobs** | n/a | n/a | One worker | Exactly-once effect through idempotency keys | Per destination | Idempotent handlers | Retried: this is a queue, not the bus |

Sizing example [I]: 10,000 online users with two devices each, one state change per user per minute,
500 open documents with two typing editors each flushing once a second and moving a cursor once a
second. That is about 170 `StateChange` doorbells, 1,000 record appends and 1,000 awareness messages a
second, fanned out to roughly 5,000 deliveries a second. Every option in section 3 handles this; the
choice is about operations, cost and where the system must run, not raw throughput.

### 2.3 Ordering

- **Per document:** the relay assigns `seq = head + 1` and the chain hash in the same Postgres
  transaction that stores the record, under the document-head row lock [S collab.md 4.3.3]. Appends to
  one document therefore commit in `seq` order and the per-document sequence has no holes.
- **Per account:** JMAP state strings; the server uses a per-account modification sequence. Pushes for
  different types need no order between them.
- **The bus need not order anything.** Some do: `NOTIFY` delivers "in the order in which the
  transactions committed" [V PostgreSQL docs]; NATS core keeps order per publisher and subject [R];
  SNS standard and SQS standard do not order and may duplicate ("messages that might arrive more than
  once or out of order") [V SQS docs]. The hub never relies on it: it keeps `next_seq` per
  (connection, document), sends records only in sequence, and on a doorbell with `seq > next` reads
  the gap from Postgres first.

### 2.4 Duplicates

Every adapter may deliver twice (SQS standard does; a reconnecting Valkey or NATS client may replay a
little; the sweep re-reports recent changes on purpose). The hub drops records with `seq < next`; the
client drops them again and verifies the chain hash [S collab.md 4.3.4]. A duplicate `StateChange`
costs at most one `/changes` call that returns nothing.

### 2.5 Back-pressure for slow clients

Each connection has one bounded outbound queue (default 256 frames or 1 MiB) and the hub never awaits a
slow socket while holding anything shared. When the queue is full the policy depends on the class [I]:

| Class | Policy when the client falls behind |
|---|---|
| `StateChange` | Coalesce: one pending "dirty" set per account, latest states win; never more than one queued |
| Document records | Drop the queued records for that document and queue one `gap{doc, from}` frame; the client reads the range by HTTP or over the socket |
| Awareness | Keep only the newest per (document, sender) |
| Any class | If the socket has not drained for 30 s, or the write deadline passes, close with 1013 (try again later); the client reconnects and catches up from Postgres |

Two library defaults must be overridden: `tungstenite`'s `max_write_buffer_size` is `usize::MAX` and
its read and write buffers are 128 KiB each [V `tungstenite` source]; with them, the benchmark used
134 KB per idle connection, against 6.2 KB with 4 KiB buffers [M]. Inside the server,
`tokio::sync::broadcast` already gives the right behaviour for a slow local subscriber task: it
receives `Lagged(n)` instead of blocking the sender, and the hub treats that as "resync these
subjects".

### 2.6 Payload limits

| Transport | Limit | Source |
|---|---|---|
| Postgres `NOTIFY` | Payload "shorter than 8000 bytes" (`BLCKSZ - NAMEDATALEN - 128`), text only; channel name ≤ 63 bytes | [V docs; `async.c`] |
| NATS | `max_payload` 1 MB default, up to 64 MB, "not recommended" over 8 MB | [V NATS config docs] |
| Valkey pub/sub | Pub/sub clients are disconnected beyond a 32 MB hard or 8 MB-for-60-s soft output buffer (`client-output-buffer-limit pubsub 32mb 8mb 60`) | [V `valkey.conf`] |
| RabbitMQ | `max_message_size` 16 MiB default, 512 MiB maximum | [V RabbitMQ configure docs] |
| SQS | 1 MiB (1,048,576 bytes) | [V SQS quotas] |
| SNS | 256 KiB default, raisable to 1 MiB per topic (`MaximumMessageSize`) | [V SNS quotas] |
| Kinesis | 10 MiB per record | [V Kinesis limits] |
| Azure Service Bus | 256 KB Standard; 100 MB Premium over AMQP | [V Service Bus quotas] |
| API Gateway WebSocket | 128 KB message, 32 KB frame (larger frames close the connection with 1009) | [V API Gateway quotas] |
| AppSync Events | 1.2 MB per publish, at most 5 events per publish; 240 KB per subscription message; events are JSON strings | [V AppSync quotas and docs] |
| AWS IoT Core | 128 KB MQTT payload; 146 KB MQTT 5 packet | [V IoT quotas] |
| Azure Web PubSub | 1 MB per message and per frame | [V Web PubSub internals] |
| Cloudflare Durable Objects | 32 MiB per received WebSocket message | [V hosting-scratch Cloudflare limits] |
| Kin's own frames | 256 KiB per frame (as `loro-protocol` [V]); bigger content goes through the blob path | [I] |

Because the bus carries doorbells and, for awareness, 192-byte bodies, every adapter fits, including
`NOTIFY`. Records above a few kilobytes never travel on the bus at all; the hub reads them from
Postgres in batches, and `collab.md`'s event stream sends them inline to clients up to 16 KiB
[S collab.md 4.3.10].

### 2.7 Fan-out cardinality and what it implies

Most subjects have few subscribers (one account's devices, one document's editors) and there are many
subjects (every online account, every open document). That favours **interest-based routing**, where
an instance receives only subjects it has subscribers for (NATS, Valkey `SSUBSCRIBE`, AMQP topic
bindings), over **broadcast to every instance** (`NOTIFY`, a fanout exchange, SNS without filter
policies), in which each instance receives every doorbell and discards most. Broadcast is fine for a
handful of instances; it is the reason for the thresholds in 8.4.

---

## 3. The options

### 3.1 Matrix

"Small scale" means one region, a few instances, a few thousand users.

| Option | Latency (typical) | Throughput | Cost at small scale | Operations | DO / AWS / Azure / self-host | Limits that matter | Rust crate (version, licence) | Verdict |
|---|---|---|---|---|---|---|---|---|
| `tokio::sync::broadcast` | µs | 5.0 to 8.0 M deliveries/s in-process [M] | $0 | None | Everywhere, one process | Memory; `Lagged` for slow receivers | `tokio` 1.54.1, MIT [V] | **Box default** |
| Postgres `LISTEN/NOTIFY` (doorbell) | ms after commit [R] | Bounded by the global commit lock for notifying transactions (3.2) | $0 extra | Low | All managed Postgres; self-host | 8000 B; one dedicated session per listener, not through PgBouncer transaction pooling [V]; 8 GB queue, `NOTIFY` fails at commit when full [V] | `sqlx` 0.9.1 (`PgListener`, exercised in `ecosystem.md` [S]) MIT OR Apache-2.0; `tokio-postgres` 0.7.18 MIT OR Apache-2.0 [V] | **Cluster default**, with the sweep |
| Postgres sweep (poll recently changed rows) | ≤ sweep interval (2 s) | One indexed range query per instance per interval | $0 | Low | Everywhere, including functions | Needs `updated_at` indexes and short write transactions | `sqlx` | **Safety net in every mode** |
| Postgres logical replication (WAL tail) | 10 to 100 ms [R] | High; no commit lock | $0, but an abandoned slot retains WAL until the disk fills [R] | Medium | AWS RDS [R], Azure Flexible (`wal_level = logical`) [V], DigitalOcean [R] | Replication role; one consumer per slot | `pgwire-replication` 0.5.0 Apache-2.0 OR MIT; `pg_walstream` 0.10.0 BSD-3; Supabase `etl` Apache-2.0, unversioned [V] | Later, only if `NOTIFY` becomes the limit and no broker is wanted |
| Valkey / Redis pub/sub | sub-ms [R] | ~10^5 to 10^6 msg/s per node [R] | DO $15; ElastiCache Valkey t4g.micro $9.34 or serverless ($0.084 per GB-hour + $0.0023 per million ECPUs); Azure Managed Redis B0 $11.68 [V] | Low to medium | Managed on all three; self-host | At-most-once [V]; output-buffer disconnects (2.6); sharded pub/sub in cluster mode [V] | `redis` 1.8.2 BSD-3; `fred` 10.1.0 MIT [V] | **First external adapter** |
| Valkey / Redis streams | ms | High | as above | Medium | as above | Persistent log with consumer groups [V] | `redis` | Not needed: Postgres is the log |
| NATS core | sub-ms [R] | Millions/s [R] | Self-host only (no managed NATS on the three) | Low (one binary) | Self-host on any | 1 MB payload default [V]; slow consumers cut at `write_deadline` 10 s [V] | `async-nats` 0.53.0 Apache-2.0 (2026-11-17) [V] | **Second adapter**, for self-hosters |
| NATS JetStream | ms | High | Self-host | Medium | Self-host | Persistence and replay [V] | `async-nats` | Not needed (D1) |
| RabbitMQ (AMQP 0.9.1) | ms [R] | 10^4 to 10^5 msg/s per queue [R] | Amazon MQ `mq.t3.micro` single instance $19.74; 3-node `mq.m7g.medium` $299.30 [V]; none managed on DO or Azure | Medium | AWS (Amazon MQ); self-host | 16 MiB [V]; exclusive queues are classic and non-durable [V] | `lapin` 4.13.0 MIT (2026-11-21); `amqprs` 2.1.5 MIT [V] | Adapter (D5) |
| LavinMQ | ms [R] | High [R] | Self-host | Low | Self-host | AMQP 0.9.1 and MQTT 3.1.1 [V] | `lapin` | Same adapter; lighter server, Apache-2.0 2.11.1 [V] |
| AMQP 1.0 / Azure Service Bus | tens of ms [R] | Thousands/s per entity [R] | Standard $10 a month base (first 13 M operations), then $0.80 per million [V] | Low | Azure | 256 KB [V]; 2,000 subscriptions per topic [V]; 5,000 AMQP connections [V] | `fe2o3-amqp` 0.18.4 MIT/Apache-2.0 (2026-10-21) [V]; `azure_messaging_servicebus` 0.21.0 is from 2024-10-15 [V] | Low priority; only on demand |
| MQTT brokers (EMQX, Mosquitto, RabbitMQ Web-MQTT, embedded Rust) | ms | High | Self-host | Medium | Self-host | EMQX is BSL 1.1 since 5.9.0, single-node production only [V]; Mosquitto 2.1.4 EPL-2.0 OR EDL-1.0, no clustering [V R] | `rumqttc` 0.25.1 / `rumqttd` 0.20.0 Apache-2.0; `rmqtt` 0.24.0; `ntex-mqtt` 10.0.2 [V] | No (3.8) |
| Kafka / Redpanda | ms to tens of ms | Very high | DO managed Kafka from $147 a month (3 nodes) [V]; MSK | High | DO, AWS; Azure Event Hubs Kafka API | Partitions, consumer groups | `rdkafka` 0.40.0 MIT (librdkafka); `rskafka` 0.6.0 [V] | No (3.9) |
| SNS + SQS | tens to hundreds of ms [R] | High | SNS $0.50 per million publishes (first million free); SQS $0.40 per million requests [V] | Low, but queue lifecycle per instance | AWS | SNS 256 KiB to 1 MiB, 12.5 M subscriptions per topic; SQS 1 MiB; standard: at least once, unordered [V] | `aws-sdk-sns` 1.124.0, `aws-sdk-sqs` 1.122.0, Apache-2.0 [V] | Adapter (D5); `cloud.md` exposes `backplane = "sqs"` in AWS `ha` |
| SQS FIFO | tens of ms | Limited per group | $0.50 per million [V] | Low | AWS | One consumer per message group | `aws-sdk-sqs` | Jobs, not fan-out |
| EventBridge | ~0.5 s [R] | 10,000 PutEvents/s in us-east-1 [V] | $1 per million custom events [V] | Low | AWS | 5 targets per rule [V] | `aws-sdk-eventbridge` 1.130.0 [V] | Integration events, not fan-out |
| Kinesis | ~200 ms [R] | 2 MB/s read per shard, 5 GetRecords/s per shard, 20 registered consumers [V] | $0.015 per shard-hour [V] | Medium | AWS | as listed | `aws-sdk-kinesis` 1.133.0 [V] | No |
| API Gateway WebSocket API | tens of ms [R] | 500 new connections/s default [V] | $0.25 per million connection-minutes, $1 per million messages (32 KB units) [V] | Low | AWS | 2 h connection, 10 min idle, 128 KB [V]; no broadcast | `aws-sdk-apigatewaymanagement` 1.123.0 [V] | Fallback edge (D10) |
| AppSync Events | tens of ms [R] | 1 M outbound/s per API default [V] | $0.08 per million connection-minutes, $1 per million operations [V] | Low | AWS | 24 h connection; channels ≤ 5 segments of ≤ 50 chars; 50 namespaces [V] | Control plane `aws-sdk-appsync` 1.136.0 [V]; publish is a signed HTTPS POST [R] | **Serverless edge** |
| AWS IoT Core (MQTT over WSS) | tens of ms [R] | 100 publishes/s per connection [V] | $0.08 per million connection-minutes, $1 per million messages (5 KB units) [V] | Low | AWS | 128 KB, 24 h WebSocket lifetime, 8 topics per SUBSCRIBE, 500,000 subscriptions per account default [V] | `aws-sdk-iotdataplane` 1.123.0; `rumqttc` [V] | Possible edge; AppSync fits browsers better |
| Azure Web PubSub | tens of ms [R] | 1,000 connections per unit; up to 1,000 units (P2) [V] | Standard $1.61 per unit-day; Premium $2.00; $1 per million 2-KB messages beyond the free 1 M per unit-day [V] | Low | Azure | 1 MB [V]; reliable subprotocol with acks [V] | REST + JWT (no crate checked) | Not in v1 (D11) |
| Azure SignalR Service | as above | as above | Same prices [V] | Low | Azure | SignalR protocol | none | No |
| Azure Event Grid MQTT broker | tens of ms [R] | 10,000 sessions and 1,000 msg/s per throughput unit; 40 TU per namespace default [V] | $0.04 per TU-hour; $1 per million operations after the first million [V] | Low | Azure | Topic spaces and client groups for authorisation; JWT or webhook authentication [V] | `rumqttc` | Possible later edge |
| Cloudflare Durable Objects | ms | per object | $0.15 per million requests (incoming WebSocket messages at 20:1), $12.50 per million GB-s with hibernation [V hosting-scratch] | Low | Cloudflare only | 32 MiB [V] | `workers-rs` [R] | Comparison only (3.13) |
| Centrifugo | ms | High | Self-host | Low to medium | Self-host | Own protocol; brokers Redis/Valkey, PostgreSQL, NATS [V] | Go server, Apache-2.0 6.10.3 [V] | Optional external edge, not embedded (3.14) |

### 3.2 Postgres `LISTEN/NOTIFY`, in detail

**What it guarantees** [V `sql-notify` docs, `pg-notify.txt`]: notifications are delivered only if the
transaction commits; a listener inside a transaction receives them only after it ends ("notification
events are only delivered between transactions"); identical channel and payload within one transaction
collapse to one; "messages from different transactions are delivered in the order in which the
transactions committed". The payload must be "shorter than 8000 bytes". A queue holds sent but
unconsumed notifications; it is "quite large (8GB in a standard installation)" (`max_notify_queue_pages
= 1048576` pages in `async.c` [V]); "if this queue becomes full, transactions calling NOTIFY will fail
at commit", and one session that `LISTEN`s and then sits in a long transaction prevents cleanup; at half
full the log names it. A transaction that executed `NOTIFY` cannot be prepared for two-phase commit.

**Listener connections.** Each listening process needs one session-level connection. PgBouncer
supports `LISTEN` in session pooling but not in transaction pooling ("Never") [V PgBouncer features];
the listener must connect directly or through a session pool. On DigitalOcean's smallest managed
Postgres (1 GiB) that is one of 22 backend connections [V DO limits]. One listener per instance is
cheap; one per WebSocket client would be absurd, and is the reason the hub multiplexes.

**The scaling problem.** Recall.ai's post (published 2025-07-01, updated 2026-05-08) describes three
outages between 2025-03-19 and 2025-03-22: with tens of thousands of concurrent writers whose
transactions issued `NOTIFY`, commits queued on `AccessExclusiveLock on object 0 of class 1262 of
database 0` and "the database's CPU, and I/O load actually plummet", because "this lock is acquired
during COMMIT queries when a transaction has previously issued a NOTIFY", "effectively ensures that only
a single COMMIT query can be handled at a time"; their fix was to stop using `LISTEN/NOTIFY` [V
Recall.ai post, `dl/recall-notify.html`]. The code they quote is `PreCommit_Notify`:
`LockSharedObject(DatabaseRelationId, InvalidOid, 0, AccessExclusiveLock)`, held "till after commit" so
that "queue entries appear in commit order" [V `async.c` REL_18_STABLE line 921].

**What 2026 changed, and what it did not.** The post's update says commit `282b1cde` (Tom Lane, from
Joel Jacobson, 2026-01-15) "has eliminated the bottleneck in the postgres core". The commit adds a
shared hash table of which backends listen on which channel, so a notifier wakes only interested
listeners and advances idle ones directly; it promises "integer multiples in NOTIFY throughput" when
"there are many listeners but only a few are interested", and "no improvement for the simplest case
where every listener reads every message" [V commit patch]. PostgreSQL 19.0, released 2026-11-19
[V versions.json], lists it as "Improve NOTIFY to only wake up backends that are listening to specified
notifications" [V release notes]. **But the heavyweight lock is still there**: `REL_19_STABLE` and
`master` still call `LockSharedObject(DatabaseRelationId, InvalidOid, 0, AccessExclusiveLock)` in the
notify path, with a new comment that "the heavyweight lock above provides this guarantee, since it
serializes all writers", and "if the heavyweight lock were ever removed for scalability reasons, we
could achieve the same guarantee by holding NotifyQueueLock in EXCLUSIVE mode" [V `async.c`
REL_19_STABLE lines 1295-1310]. My reading [I]: version 19 makes each notifying commit cheaper (no
signal storm while the lock is held) but notifying commits still run one at a time. The Recall.ai
update overstates the fix; for planning, treat `NOTIFY` as "serialised across the whole server" on every
supported version (14 reached end of life on 2026-11-12; 15 to 19 are supported [V versions.json]).

**Mitigations that keep it the default** [I, from the code and docs above]:

1. **Never `NOTIFY` in an application transaction, and never from a trigger.** The write commits
   without touching the lock. The committing handler hands `(subject, cursor)` to the instance's
   notifier task.
2. **One notifier per instance, batched.** It sends at most one transaction per 10 ms, holding every
   pending doorbell (deduplicated per subject, highest cursor wins) in one `NOTIFY kin_rt, '<batch>'`
   (or `pg_notify`) up to 7,900 bytes, splitting larger batches. Ten instances then take the lock at
   most 1,000 times a second, briefly.
3. **`SET LOCAL synchronous_commit = off`** in the notifier transaction, so the lock is not held across
   a WAL flush; a doorbell lost in a crash is repaired by the sweep. `synchronous_commit` is
   user-settable per transaction [R].
4. **The sweep.** Every 2 s each instance runs
   `SELECT doc_id, head_seq FROM doc_head WHERE updated_at > now() - interval '10 seconds'` and the same
   for account state, filters by its local subscriptions, and treats any advance as a doorbell. This
   bounds staleness when a doorbell is lost (crash between commit and notify, listener reconnect,
   failover, full queue). It needs an index on `updated_at` and write transactions shorter than the
   window (set `idle_in_transaction_session_timeout` and a statement timeout on the write path).
5. **Monitor** `pg_notification_queue_usage()` and alert above 1%; after any listener reconnect or
   database failover, re-`LISTEN` and run one sweep with a 120-s window.
6. If doorbells exceed the thresholds in 8.4, move the bus to Valkey or NATS; the application code
   does not change.

### 3.3 Tailing the WAL by logical replication

A logical replication slot with `pgoutput` streams every committed change without any commit-time lock,
so it is the "every change, no doorbell lost" option. Costs: a replication role, `wal_level = logical`
(a restart on some services), and the operational hazard that a stalled or forgotten slot makes the
server retain WAL until the disk fills [R]. Azure Flexible Server supports native logical replication,
`pglogical` and logical decoding [V Azure docs]; RDS supports it with `rds.logical_replication` [R]; I
did not verify DigitalOcean. Rust clients exist: `pgwire-replication` 0.5.0 (2026-10-19, "designed for
CDC, change streaming, and WAL replay systems", Apache-2.0 OR MIT), `pg_walstream` 0.10.0 (BSD-3), and
Supabase's `etl` (Apache-2.0, "holding the first versioned" release) [V]. Supabase Realtime (Elixir,
Apache-2.0, v2.174.0) offers "Postgres Changes" beside broadcast and presence [V README], built on
logical replication as far as I know [R]. For Kin it would
be one tailer per cluster that republishes doorbells over another bus, which is more moving parts than
the notifier plus sweep. Keep it as an option, not a plan.

### 3.4 Redis and Valkey

- **Pub/sub** is at-most-once: "Valkey' Pub/Sub exhibits at-most-once message delivery semantics"
  [V valkey-doc]. Sharded pub/sub (`SSUBSCRIBE`/`SPUBLISH`, since Redis 7.0) confines a channel to its
  shard, so a cluster scales by adding shards [V]. A subscriber that cannot keep up is disconnected at
  the output-buffer limit (`client-output-buffer-limit pubsub 32mb 8mb 60` [V `valkey.conf`]), which
  for Kin is a reconnect plus sweep.
- **Streams** add persistence and consumer groups [V]; not needed (D1).
- **Licence history:** Redis 7.2 and earlier are BSD-3; Redis moved to RSALv2 or SSPLv1 in 2024 [R];
  "Starting with Redis 8, Redis Open Source is moving to a tri-licensing model" with a choice of
  RSALv2, SSPLv1 or AGPLv3 [V Redis `LICENSE.txt`]; latest 8.12.0 [V]. Valkey is the Linux Foundation
  fork under BSD-3, latest 9.2.0 [V `COPYING`, releases]. Kin bundles neither, so this decides only what
  the documentation and Terraform name: Valkey, which is also cheaper on ElastiCache ($0.0128 an hour
  for `cache.t4g.micro` against $0.016 for Redis OSS [V]) and is all DigitalOcean offers (versions 8
  and 9, 9 by default [V DO Valkey limits]). Azure's offering is Azure Managed Redis (B0 $0.016 an hour
  [V]); the older Azure Cache for Redis tiers retire on 2028-09-30 [V].
- **Crate:** `redis` 1.8.2 (BSD-3, 2026-11-14; 2.0 is at rc.3) [V], which has async pub/sub and RESP3
  push. `fred` 10.1.0 (MIT) has had no release since 2025-02 [V].

### 3.5 NATS

NATS core is "at most once", "fire-and-forget", memory only [V NATS docs]; JetStream adds persistence
[V]. Server 2.15.3, Apache-2.0 [V]; `async-nats` 0.53.0 [V]. Subjects are dot-separated tokens with `*`
and `>` wildcards [R], the same grammar Kin's subjects use (8.1), and routing is interest-based. It is
the best technical fit for a self-hosted cluster; none of the three clouds manages it (Synadia sells a
hosted service [R]), which is why it is second to Valkey.

**Its WebSocket listener, and whether browsers should use it.** The server can listen for WebSocket
clients, with TLS required by default, `same_origin` and `allowed_origins` checks, compression, a
`jwt_cookie` option that reads the user JWT from a cookie, and `no_auth_user` [V NATS WebSocket
config]; frames must be binary [V]. Browsers should not connect to it in Kin (D13): it would publish
internal subjects to the internet; NATS permissions (static, or minted by an auth-callout service) would
have to mirror every Kith share and be revoked by disconnecting; it is a second public protocol to
harden against abuse; JMAP clients need RFC 8620 and RFC 8887 anyway; and the box mode has no NATS.

### 3.6 AMQP 0.9.1: RabbitMQ, Amazon MQ, LavinMQ

- **Mechanics for fan-out.** "Fanout exchanges route a copy of every message published to them to every
  queue, stream or exchange bound to it" [V]. A topic exchange matches dotted routing keys, and a
  binding of `#` "makes the topic exchange act like a fanout" [V]. Each instance declares a
  server-named queue that is exclusive ("used by only one connection and the queue will be deleted when
  that connection closes") and auto-delete; "exclusive queues should almost always be server-named"
  [V]. Such a queue is a classic, non-durable queue; "non-durable exclusive queues" remain supported
  while transient non-exclusive queues are deprecated [V]. Quorum queues "cannot be exclusive" and are
  "not meant to be used as temporary queues" [V]. Publish with `delivery_mode = 1` (transient), bind
  only the subjects the instance has subscribers for (interest routing), and cap the queue with
  `x-max-length` and a message TTL so a stalled instance cannot grow the broker.
- **Streams** are RabbitMQ's alternative for "fan-out notifications" with repeatable reads [V quorum
  docs]: each instance reads from the end of one stream, so there is no queue churn, at the price of
  retention settings.
- **Browsers:** the Web-MQTT plugin (port 15675, `/ws`) and Web-STOMP give browsers MQTT or STOMP over
  WebSocket [V]; Amazon MQ for RabbitMQ does not list either among its plugins [V]. Not used (D13).
- **Licence and versions:** RabbitMQ server 4.4.1, core "licensed under the MPL 2.0" [V]; RabbitMQ 4
  also speaks AMQP 1.0 natively [V `amqp.md`]. LavinMQ 2.11.1, Apache-2.0, written in Crystal,
  "implementing the AMQP 0-9-1 and MQTT 3.1.0, 3.1.1 protocols" [V].
- **Prices:** Amazon MQ RabbitMQ `mq.t3.micro` single instance $0.02704 an hour ($19.74 a month);
  3-node `mq.m7g.medium` $0.41 an hour ($299.30) [V]. DigitalOcean and Azure have no managed RabbitMQ.
- **Crate:** `lapin` 4.13.0 (MIT, 2026-11-21, MSRV 1.89) [V]; `amqprs` 2.1.5 (MIT) [V].

### 3.7 AMQP 1.0 and Azure Service Bus

Service Bus topics fan out to subscriptions; a per-instance subscription that the instance creates and
that deletes itself when idle (auto-delete on idle has a 5-minute minimum [R]) gives the same shape as
SNS plus SQS. Limits: 2,000 subscriptions per topic, 10,000 topics or queues per namespace (Standard),
256 KB messages, 5,000 AMQP connections per namespace [V]. Standard costs $10 a month including the
first 13 million operations, then $0.80 per million [V]. The Rust story is weak: the official
`azure_messaging_servicebus` crate is still 0.21.0 from 2024-10-15 while the new Azure SDK reached
`azure_core` 1.1.0 [V]; `fe2o3-amqp` 0.18.4 (2026-10-21) is the maintained AMQP 1.0 client [V]. On Azure
the Postgres doorbell or Azure Managed Redis does the same job with less code, so this adapter is built
only on request.

### 3.8 MQTT brokers and MQTT over WebSocket

MQTT would let browsers subscribe to topics directly with per-topic ACLs, which is the same objection
as D13 plus a second client protocol. The broker licences also cut the field: EMQX moved everything to
the Business Source License 1.1 from 5.9.0, with production use limited to "a single node" not offered
"on a hosted or embedded basis" [V EMQX README and LICENSE]; Mosquitto 2.1.4 (2026-11-17) is EPL-2.0 OR
EDL-1.0 [V] and has no clustering [R]. Embeddable Rust brokers exist (`rumqttd` 0.20.0 Apache-2.0,
`rmqtt` 0.24.0, `ntex-mqtt` 10.0.2 [V]). The managed MQTT services are the interesting part, as edges:
AWS IoT Core (custom authorizers run a Lambda per connection; 24-hour WebSocket lifetime [V]) and Azure
Event Grid's MQTT broker (JWT or webhook authentication, 10,000 sessions per throughput unit [V]). Their
authorisation is by topic templates and client groups, which suits per-account subjects
(`acct/${client.authenticationName}/#`) better than ad-hoc document shares; the capability channel names
of 7.3 remove that difference. Not in v1.

### 3.9 Kafka and Redpanda: why not

Kafka is a partitioned durable log for analytics and work distribution. Fan-out to every instance means
a consumer group per instance reading every partition, offset bookkeeping, partition counts sized in
advance, and retention that duplicates Postgres. It costs: DigitalOcean's managed Kafka starts at $147 a
month for three nodes [V]; Redpanda's core is under BSL with a future change date to Apache 2.0, and its
enterprise features under the Redpanda Community License [V]. Kafka itself is Apache-2.0 [V]. None of
the three Kin workloads benefits from what Kafka is good at.

### 3.10 AWS services, one by one

| Service | Role it could play | Facts | Verdict |
|---|---|---|---|
| SNS + SQS | Bus | Per-instance standard queue (retention can be as low as 60 s [V]), subscribed with raw message delivery; long polling up to 20 s [V]; SNS standard topics take 12.5 M subscriptions, and regional publish quotas are in the tens of thousands of messages a second (the quota page's example is 30,000) [V]; SNS → SQS deliveries are free [V]. Needs a janitor for queues of instances that died, and IAM rights to create, subscribe and delete queues | Adapter, later (D5) |
| SQS FIFO | Jobs | Ordered per message group, deduplicated; still one consumer per message | Outbound mail queue in a serverless mode |
| EventBridge | Integration | $1 per million events, 5 targets per rule [V] | Third-party event subscriptions, not realtime |
| Kinesis | No | Per-shard read limits and 20 consumers [V] | No |
| Amazon MQ | Bus | RabbitMQ engine; prices in 3.6 | Through the AMQP adapter |
| ElastiCache Valkey | Bus | t4g.micro $9.34 a month; serverless $0.084 per GB-hour [V] | Through the Valkey adapter |
| API Gateway WebSocket APIs | Edge | `$connect`/`$disconnect`/routes invoke Lambda; the backend pushes with `POST /@connections/{id}` and can `GET` or `DELETE` a connection [V]; no broadcast; quotas in 2.6 | Fallback edge |
| AppSync Events | Edge | Clients subscribe to channels over one WebSocket with several subscriptions, wildcard channel paths, authorisation by API key, Cognito, OIDC, IAM or Lambda; namespace handlers `OnPublish` and `OnSubscribe` can reject [V]; connections last up to 24 h; authorisation is sent as a `header-<base64url>` subprotocol beside `aws-appsync-event-ws` [V] | **Serverless edge** |
| IoT Core | Edge | MQTT over WSS; prices and quotas in 3.1 | Possible, not first |
| Lambda response streaming | SSE edge | 200 MB streams since 2025-07-31; first 6 MB uncapped then 2 MBps; "streamed responses are not interrupted or stopped when the invoking client connection is broken", billed for the full duration; function URLs "do not support response streaming within a VPC environment" [V hosting-scratch] | Small deployments only (6.2) |
| Lambda MicroVMs | Per-document relay? | One environment per user or session with its own HTTPS endpoint, WebSocket connections, up to 8 hours [V hosting-scratch] | Interesting for affinity (4); not evaluated further |

### 3.11 Azure services

| Service | Facts | Verdict |
|---|---|---|
| Web PubSub | A unit "supports up to 1,000 concurrent connections"; 1 to 100 units on Standard and Premium P1, 100 to 1,000 on Premium P2; default quota 150 units per subscription per region; billing counts units by allocated time and outbound traffic in 2-KB messages, with a free quota of 2,000,000 KB a unit-day; $1.61 per Standard unit-day, $2.00 Premium, $1 per million extra messages [V]; MQTT and Socket.IO support; a "reliable" JSON subprotocol with ack ids for reconnection and recovery [V] | Not in v1; adapter on demand |
| SignalR Service | Same prices [V]; SignalR's protocol | No |
| Service Bus | 3.7 | On demand |
| Event Grid (namespaces, MQTT broker) | 3.8; $0.04 per TU-hour [V] | Possible later edge |
| Azure Managed Redis | B0 $11.68 a month [V] | Through the Valkey adapter |
| Container Apps | WebSocket and HTTP/2 ingress, request timeout 240 s, idle request timeout 4 to 30 minutes (environment or premium ingress), sticky sessions by cookie [V hosting-scratch, `dl/az-aca-*`] | Where Kin's hub runs on Azure |

### 3.12 DigitalOcean

- **Managed Valkey:** single node from $15 a month (1 GiB), high availability from $30 plus a $30
  standby [V]; no backups, no native connection pooling [V].
- **Managed Kafka:** from $147 a month [V]. Not used.
- **Load balancers carry WebSockets** "without any additional configuration", with "a special one
  hour inactivity timeout instead of the default 60 second timeout"; plain HTTP (and therefore SSE)
  idles out after 60 s by default, configurable 30 to 600 s [V]. A regional HTTP balancer costs $12 a
  node, each node adding up to 10,000 simultaneous connections; a network (layer 4) balancer is $15 a
  node with "no defined upper limit on connections" and 50 Mbps per node [V].
- **App Platform** carries WebSockets (DigitalOcean's own archived sample app is a WebSocket server
  [V hosting-scratch]), routes traffic "through Cloudflare's global CDN", and downgrades HTTP/2 and
  HTTP/3 to HTTP/1.1 toward the container [V DO limits]. A community question reports SSE streams that
  stay "pending" on App Platform [V that the report exists]; I found no official statement, so test SSE
  there before relying on it and prefer WebSocket on App Platform [I]. Cloudflare's 100-second request
  timeout applies in front [S cloud.md 6.1].

### 3.13 Cloudflare Durable Objects, as a comparison

A Durable Object is one single-threaded actor per id, globally unique, with its own storage: the
"one process per document" of section 4, sold as a service. The Hibernation WebSocket API lets an
object sleep without dropping its clients; idle hibernated sockets accrue no duration; outgoing
WebSocket messages are free and incoming ones are billed at 20:1 as requests ($0.15 per million);
duration is $12.50 per million GB-s at 128 MB [V hosting-scratch Cloudflare pricing]. PartyServer
(ISC, 0.5.10) is the library on top [V]. It is the cleanest affinity design available anywhere, and it
is not one of the three targets.

### 3.14 Open-source realtime servers

| Server | Licence, version | What it is | For Kin |
|---|---|---|---|
| Centrifugo | Apache-2.0, 6.10.3 [V] | Go; WebSocket, HTTP-streaming, SSE, gRPC, WebTransport (experimental); channel history with "automatic message recovery upon reconnect"; presence; delta compression; brokers Redis/Valkey, PostgreSQL or NATS; JWT or proxy authentication [V README] | The best "buy" option, as an optional external edge behind an `Edge` adapter. Not embedded: a second container in the box mode, its own protocol (JMAP clients need RFC 8620/8887), and its history duplicates Postgres |
| Mercure | AGPL-3.0, 1.1.6 [V] | SSE hub (Go) | Licence rules out bundling |
| Soketi | AGPL-3.0, 1.6.1 [V] | Pusher protocol on uWebSockets.js | Licence, protocol |
| Sockudo | MIT `LICENSE` (crates.io metadata says "non-standard"), 5.2.0 [V] | Rust, Pusher-compatible, adapters for Redis, NATS, Kafka [V] | Pusher protocol does not fit JMAP; worth reading for its adapter layer |
| Supabase Realtime | Apache-2.0, v2.174.0 [V] | Elixir; broadcast, presence, Postgres changes over WebSocket [V] | Prior art for presence and WAL-driven change streams |
| socketioxide | MIT, 0.18.9 [V] | Socket.IO server for tower/axum | No |

### 3.15 Purpose-built CRDT sync servers

All of them assume the server can read the document, or use a protocol Kin does not; `collab.md`
D3 already chose an own sealed relay. What each contributes:

| Server | Licence, version | Model | Lesson |
|---|---|---|---|
| Hocuspocus | MIT, v4.9.0 [V] | Node; holds decoded Yjs documents; extensions for storage and Redis scaling [V] | Readable mode only [S collab.md] |
| y-sweet | MIT, 0.9.1 (2025-09-16) [V] | Rust `yrs` server; persists to S3; "scales horizontally with a session backend model" through Plane (MIT, 0.5.5) [V] | Affinity by design (section 4) |
| y-redis → y/hub | AGPL-3.0 or proprietary [V] | "y-websocket compatible backend using Redis for scalability", "beta"; updates stream through Redis (6.2 or later, or Valkey) and persist to S3 or Postgres; the server loads the Yjs document into memory only for part of its work [V README] | Shows the "stream through Redis, store in S3" shape; licence excludes it |
| PartyServer | ISC, 0.5.10 [V] | Durable Objects rooms | 3.13 |
| automerge-repo-sync-server | MIT, v0.3.0 [V] | "A very simple" sync server for `automerge-repo` [V] | No |
| Loro protocol | MIT, `loro-protocol` 0.3.0, `loro-websocket` 0.6.2 [V] | "multiplex multiple rooms on one connection, 256 KiB max per message, large update fragmentation", acks, room eviction; Rust minimal server [V] | Framing for `kin.v1` (5.10) |

---

## 4. Affinity instead of a bus

**The idea.** Route every client of one document to the same instance, so document traffic never
crosses instances: Figma runs a multiplayer process per document and clients of that document connect
to it [S client.md, figma.com blog]; y-sweet's "session backend" with Plane starts a backend per
document and routes to it [V READMEs]; Durable Objects make it a platform feature (3.13).

**What it would buy Kin.** With a sealed relay there is no decoded document to hold in memory, so the
classic benefit, server-side state and in-memory merge, does not exist (`collab.md` D18 rejects sticky
in-memory rooms for this reason). What remains: document records and awareness stay inside one process,
so the bus carries only account doorbells; and the instance could sequence appends in memory, though the
sequence must still be committed to Postgres before it is acknowledged.

**What it would cost.**

| Concern | Affinity | Bus (recommended) |
|---|---|---|
| Routing | Consistent hash of the document id. ALB, Azure Application Gateway and DigitalOcean's balancer offer cookie stickiness only, not hashing on a path; Application Gateway says routing a client to the same backend "isn't supported" [V App Gateway FAQ]. So: an internal redirect to per-instance hostnames, or a proxy hop between instances | Any instance; the balancer needs no configuration |
| Client connections | One socket per instance that homes one of the user's open documents, plus one for JMAP | One socket |
| Instance failure | Its documents re-home on the hash ring; clients reconnect and catch up from Postgres | Clients reconnect anywhere and catch up from Postgres |
| Deploys | Draining moves documents; for a moment two instances may serve one document, so in-memory sequencing needs a lease (advisory lock or row lease) and a fencing check on commit | Nothing special |
| Split brain | Without a lease, two sequencers; with database sequencing it is harmless but fan-out is incomplete for the clients on the wrong instance, so a bus is still needed as a fallback | n/a |
| Hot documents | One instance carries a 200-person meeting | Spread across instances, at the price of bus traffic |
| Serverless | Not applicable (no addressable instance), except Durable Objects or per-session MicroVMs | Managed edge |

**Recommendation.** A bus now, affinity never by default. Subjects are already per document (8.1),
so a later router that pins large documents to an instance (say above 50 concurrent sessions) can be
added without changing clients or handlers. Revisit if bus deliveries exceed about 50,000 a second or if
a Cloudflare or MicroVM hosting mode is ever wanted.

---

## 5. The edge in Rust

### 5.1 Crates

| Crate | Version, licence | Notes |
|---|---|---|
| `axum` | 0.8.9, MIT (2026-04-14) [V] | `ws` feature on `tokio-tungstenite` 0.29 in the released version (the main branch moved to 0.30) [V `Cargo.lock`, `Cargo.toml`]. WebSockets over HTTP/2 by routing with `any(handler)` instead of `get` [V CHANGELOG]. `WebSocketUpgrade` sets read and write buffer sizes, `max_write_buffer_size`, `max_message_size`, `max_frame_size`, and since 0.8.9 `requested_protocols` and `set_selected_protocol` [V]. Unreleased: `serve::ConnectionLifetimeLimits` with `MaxConnectionAge` (jitter and grace) and `ListenerExt::limit_connections` [V CHANGELOG], both useful for draining |
| `tokio-tungstenite` / `tungstenite` | 0.30.0, MIT / MIT OR Apache-2.0 (2026-07-11) [V] | Defaults: 128 KiB read and write buffers, unbounded write backlog, 64 MiB messages, 16 MiB frames [V source]. Override all of them |
| `fastwebsockets` | 0.10.0, Apache-2.0 (2025-01-14; a 0.8.1 backport on 2026-01-01) [V] | Deno's lower-level implementation; quiet for nearly two years. Not needed |
| `tokio-websockets` | 0.13.3, MIT [V] | Alternative; no reason to switch |
| `hyper` / `hyper-util` | 1.12.0 / 0.1.21, MIT [V] | SSE responses are streaming bodies |
| `governor` / `tower_governor` | 0.10.4 MIT / 0.8.0 MIT OR Apache-2.0 [V] | GCRA rate limits (5.8) |
| `rustls` / `tokio-rustls` | 0.23.46 / 0.26.6 [V] | TLS in-process when behind a layer-4 balancer (`conventions.md` reuses `pvlt`'s TLS accept loop) |
| `wtransport`, `web-transport-quinn`, `h3-webtransport`, `quinn` | 0.7.2; 0.13.6; 0.1.2; 0.11.12 [V] | WebTransport, if ever (5.2) |
| Client side (WASM) | `gloo-net` 0.8.0, `web-sys` 0.3.107, `ws_stream_wasm` 0.7.5 (Unlicense), `tokio-tungstenite-wasm` 0.9.0; `eventsource-stream` 0.2.3 [V] | The engine reads SSE with `fetch` streaming [S client.md] |

### 5.2 HTTP/2, HTTP/3 and WebTransport

- **WebSockets over HTTP/2 (RFC 8441)**: extended `CONNECT` with `:protocol`, enabled by
  `SETTINGS_ENABLE_CONNECT_PROTOCOL` [V RFC]. axum supports it [V]. The edges mostly do not pass it:
  CloudFront accepts viewer WebSockets "over HTTP/1.1" only, though it may use RFC 8441 toward the
  origin [V CloudFront docs]; ALB upgrades "an existing HTTP/1.1 connection" [V]. It helps only when Kin
  terminates TLS itself behind a layer-4 balancer; turn it on (it costs one `any()`), expect few
  clients to use it.
- **WebSockets over HTTP/3 (RFC 9220)**: same mechanism on HTTP/3 [V RFC]; browser support is absent
  as far as I know [R]. Ignore.
- **WebTransport**: caniuse now marks it supported in Chrome 97+, Edge 98+, Firefox 114+ and Safari and
  iOS Safari from 26.4 [V caniuse data]; the IETF documents are still Internet-Drafts
  (`draft-ietf-webtrans-http3-17`, `-http2-16`, `-overview-14`, all updated 2026-11-02) [V datatracker].
  For Kin it would need UDP passthrough to the instance (NLB UDP, DigitalOcean network balancer, Azure
  Load Balancer) and in-process TLS, and its gain (no head-of-line blocking between awareness and
  records, datagrams for cursors) is small at Kin's rates. Revisit when the drafts are RFCs.

### 5.3 Server-sent events: the JMAP baseline and the document stream

- **JMAP event source** [S jmap.md 4.10]: authenticated `GET` with `types`, `closeafter` (`state` ends
  the response after one state event, designed for environments that cannot hold connections; `no`
  keeps it open) and `ping` (seconds; the server may clamp, but its minimum must not exceed 30 and its
  maximum must not be below 300). Events named `state` carry a `StateChange`; the server SHOULD set an
  `id` that encodes the whole visible state and use `Last-Event-ID` to replay on reconnect.
- **Document stream** [S collab.md 4.3.10]: `GET /collab/v1/events?docs=...`, one stream per engine for
  all open documents, `id: {doc}:{seq}`, records inline up to 16 KiB and hints above, resume with
  `Last-Event-ID`. Because one `Last-Event-ID` names only the last document, the engine should also put
  each document's cursor in the query on reconnect (`docs=d1:57,d2:301`) [I]. SSE is text, so binary
  records are base64url (a third more bytes).
- **Up**: `POST /collab/v1/docs/{doc}/records` and a rate-limited awareness `POST`. Over HTTP/2 these
  share one connection with the stream; over HTTP/1.1 the browser's six-connection limit per origin
  [R] is why the engine is one leader tab [S client.md 3.4].
- **Intermediaries**: send `Content-Type: text/event-stream`, `Cache-Control: no-cache`, chunked
  transfer, and a comment line (`:\n\n`) every 25 s. Azure Application Gateway needs response buffering
  disabled and a backend request timeout longer than the gap between events [V hosting-scratch]; Azure
  API Management's Consumption tier does not hold long-running connections [V hosting-scratch]; Azure
  Front Door does not support SSE at all [V hosting-scratch]; DigitalOcean's balancer idles HTTP out
  after 60 s [V]. `hosting.md` owns the per-edge detail.

**SSE against WebSocket for Kin's traffic:**

| | SSE (+ POST) | WebSocket |
|---|---|---|
| JMAP push | Native (RFC 8620) | RFC 8887 `WebSocketPushEnable` with `pushState` [S jmap.md] |
| Documents | Works; every upward record or cursor is a request | Better: frames both ways on one socket |
| Resume | `Last-Event-ID` plus cursors | Cursors in `sub` frames |
| Authentication | Cookie or `Authorization` on `fetch` | Cookie on the handshake (with an `Origin` check), or a ticket |
| Function platforms | Streams up to 15 or 30 minutes (6.2) | Only through a managed service |
| Restrictive proxies | Plain HTTPS; survives most | Sometimes blocked |
| Memory per idle connection, measured | 32 KB plain (hyper defaults) [M] | 6.2 KB plain, 14.1 KB TLS, with 4 KiB buffers [M] |
| Fan-out throughput, measured, same machine | 511,000 events/s paced, 3 to 4.8 million burst (hyper batches writes) [M] | 342,000 frames/s paced plain, 118,000 over TLS [M] |

**Recommendation.** Serve both from the same hub. Kin's engine prefers WebSocket (`kin.v1`, falling
back to `jmap`) and drops to POST plus SSE when the socket fails twice, when the session or the hosting
mode says sockets are unavailable, or behind Front Door. Third-party JMAP clients get the event source,
RFC 8887 and Web Push, as `jmap.md` D10 requires.

### 5.4 Memory per connection and realistic counts

Measured with the harness in Appendix A (Apple M4 Max, macOS, loopback, client and server on one
machine; RSS deltas; macOS can compress idle pages, so these are approximate) [M]:

| Server | Idle memory per connection | Fan-out (one message, every subscriber), burst | Paced (one message every 20 ms) |
|---|---|---|---|
| axum WebSocket, `tungstenite` defaults (128 KiB buffers), plain | 134 KB | 564,525 frames/s (3,271 connections) | 144,306/s |
| axum WebSocket, 4 KiB read and write buffers, plain | 6.2 KB (14,223 connections) | 545,909 frames/s | 341,882/s |
| Same, TLS 1.3 (`rustls`, `ring`) | 14.1 KB (12,000 connections) | 454,369 frames/s | 117,954/s |
| axum SSE, `Body::from_stream`, hyper defaults, plain | 32.2 KB (12,000 streams), 34 KB after traffic | 2,977,604 and 4,797,286 events/s | 511,177/s |
| In-process `broadcast` only | n/a | 5.0 M (1,000 subscribers) to 8.0 M (100,000) deliveries/s | n/a |

What this says [I]:

- **Buffers decide memory.** Tuned WebSockets need about 6 KB plain and 14 KB with TLS in the server;
  an SSE stream with hyper's defaults needs about 32 KB. A 1 GiB instance whose application needs
  300 MB (`cloud.md` A1) can hold about 50,000 TLS WebSockets or 20,000 SSE streams on memory alone.
  File descriptors must be raised (`nofile`), and the kernel's socket buffers add more under load.
- **Batching decides throughput.** The paced runs wake every connection task once per message and
  write each frame with its own syscall (and TLS record); that is the realistic pattern at low rates,
  and the bottleneck. hyper's SSE writes were coalesced; the WebSocket loop flushed per message. The
  hub should encode each message once into shared `Bytes`, drain each connection's queue with `feed`
  and flush once per wakeup.
- **The numbers far exceed the need.** On a 2-vCPU cloud VM expect perhaps a tenth of these rates
  [I]: still tens of thousands of deliveries a second, against about 5,000 in the 10,000-user example
  of 2.2.

### 5.5 Heartbeats and load-balancer timeouts

| Hop | Idle behaviour | Source |
|---|---|---|
| AWS ALB | Idle timeout 60 s default, 1 to 4000 s; HTTP/2 PINGs do not reset it; deregistration delay 300 s default; WebSockets not supported with "target optimizer" | [V] |
| AWS NLB | TCP idle 350 s default, 60 to 6000 s; TLS listeners fixed at 350 s | [V] |
| CloudFront | Viewer WebSockets over HTTP/1.1 only | [V] |
| API Gateway WebSocket | 10 min idle, 2 h maximum | [V] |
| AppSync Events | Server sends `ka`; client closes if none within `connectionTimeoutMs`; 24 h maximum | [V] |
| Azure Load Balancer (Standard) | 4 to 100 min, 4 min default; TCP reset on idle optional | [V] |
| Azure Application Gateway | Frontend TCP idle 4 min default; HTTP/2 idle 180 s fixed; the backend request timeout applies to the WebSocket session; WAF does not inspect frames | [V] |
| Azure Front Door | WebSocket idle 5 min; disable caching on WebSocket routes; no SSE | [V] |
| Azure Container Apps | Request timeout 240 s; idle request timeout 4 to 30 min | [V] |
| DigitalOcean balancer | WebSocket inactivity 1 h; HTTP idle 60 s default (30 to 600 s) | [V] |
| DigitalOcean App Platform | Through Cloudflare's CDN; 100-s request timeout | [V DO; S cloud.md] |

Default heartbeat 25 s for both WebSocket pings and SSE comments (D15; `cloud.md` A17 asks for at most
30 s). The client treats two missed heartbeats as a dead connection [S client.md]. At very large
connection counts heartbeats dominate egress (8.6), so the interval is a setting
(`KIN_REALTIME_PING_SECS`) that an operator behind an NLB or a DigitalOcean network balancer can raise
to 120 s.

### 5.6 Authentication at the upgrade, and when it expires

- **Kin's web client** sends the `__Host-kin_session` cookie of the backend-for-frontend session
  [S kith.md 6.2] on the same-origin handshake. The server must check `Origin` against the deployment's
  origins (cross-site WebSocket hijacking) [S client.md, jmap.md 4.11]; `SameSite=Strict` helps but is
  not the defence.
- **Native and third-party clients** send `Authorization: Bearer` on the handshake, as RFC 8887 §4.1
  expects [S jmap.md 4.11].
- **Third-party browser clients** cannot set headers on a WebSocket. Give them a ticket: an
  authenticated `POST /realtime/ticket` returns a random, single-use value valid for 30 s, passed as a
  query parameter; it is useless after the handshake, so its appearance in access logs does not matter
  [I]. (AppSync's way, a base64url header in `Sec-WebSocket-Protocol` [V], keeps the token out of the
  URL but puts a long-lived token in a header that proxies may log; the ticket is better for Kin.)
- **Expiry.** Access tokens live 15 minutes [S kith.md]. Under the cookie session the server refreshes
  tokens itself and the socket lives on until the session ends or the device is revoked, when the hub
  closes it with 1008. Bearer clients on `jmap` are closed with 1008 at token expiry and reconnect with
  `pushState`, as RFC 8887 allows [S jmap.md]; on `kin.v1` they may instead send a `reauth` frame with
  a fresh token before expiry [I].

### 5.7 Authorisation per subscription, and revocation

- Each `sub` (document, account, event stream) is one Cedar decision through Kith
  (`Engine::authorize`, 30 to 70 µs [S kith.md D7]), recorded with the decision's inputs: principal,
  resource, the share or role row versions, and the document's keyring epoch.
- **Revocation is an event plus a re-check** [I]. When a share row is deleted, a role changes, a device
  is revoked or a keyring lineage is bumped (removal re-keys, [S collab.md 4.3.6]), the handler
  publishes a control doorbell on `t.{tenant}.p.{principal}` or on the document's subject. Every hub
  re-evaluates the matching subscriptions and ends those no longer allowed with
  `unsubscribed{reason: revoked}`. Because control doorbells are as lossy as any other, every hub also
  re-evaluates all its subscriptions every 5 minutes, and every reconnect re-authorises from scratch, so
  a missed revocation lasts at most 5 minutes; Kith's own token staleness bound is 15 minutes
  [S kith.md 4.5]. Sealed content is also protected by keys: after a re-key, a removed member who still
  received records could not open new ones [S collab.md].

### 5.8 Per-tenant rate limits

Token buckets (GCRA, `governor`) at three levels [I]: per tenant (connections, subscriptions, inbound
frames a second, bytes a second), per principal (default 20 connections, 256 subscriptions, 50 frames a
second, awareness at most 5 a second per document [S collab.md]) and per connection. Cluster-wide
budgets are approximated by dividing by the instance count, or shared through Valkey when present;
`cloud.md` S6 and A14 want limits and bans in Postgres or shared through the backplane, which fits.
Metrics: `push_connections{transport}` per `cloud.md` 8, plus queue drops and resyncs per class.

### 5.9 Graceful deploys

On SIGTERM [I]: stop accepting upgrades, fail `/readyz` so the balancer drains, then close connections
spread over the drain window (for example 5% a second, inside ALB's 300-s deregistration delay [V]) with
a `bye{retry_after}` frame or close code 1012 (service restart), and end SSE streams. Clients reconnect
with exponential backoff and full jitter (1 s doubling to 60 s [S client.md]) and resume from their
cursors; the catch-up reads are index range scans. A separable `realtime` role (6.1) lets operators
replace API instances without touching sockets. axum's coming `MaxConnectionAge` with jitter does the
same continuously and rebalances after scale-out [V CHANGELOG, unreleased].

### 5.10 Several subscriptions over one socket

- **`jmap`** (RFC 8887, unchanged): text frames only, JSON `Request`/`Response`, `StateChange`,
  `WebSocketPushEnable{dataTypes, pushState}`; binary frames are ignored or closed with 1003; uploads
  and downloads stay on HTTP [S jmap.md 4.13]. For third-party JMAP clients and as the engine's
  fallback.
- **`kin.v1`** (Kin's engine; offered first, chosen with `set_selected_protocol` [V axum 0.8.9]) [I]:
  - Text frames are RFC 8887 messages, byte for byte, so the engine's JMAP transport code is the same.
  - Binary frames are the document relay, multiplexed by stream id, with a varint frame type:
    `sub{stream, doc, after_seq}`, `unsub`, `append{stream, batch}` → `ack{seq, chain_hash}`,
    `rec{stream, seq, envelope}`, `aware{stream, sealed}`, `gap{stream, from}`, `resync{stream}`,
    `reauth{token}`, `bye{reason, retry_after}`. At most 256 KiB per frame, larger updates fragmented,
    as `loro-protocol` does [V]. The envelope is `collab.md`'s (4.3.2), unchanged.
  - One socket per engine (the leader tab [S client.md]) carries mail push and every open document.

This is the "shared socket" `collab.md` 4.3.10 defers to this report: its WebSocket binding is the
binary half of `kin.v1`, carrying the same records as its HTTP binding.

### 5.11 GraphQL subscriptions (R19)

`api.md` makes GraphQL a generated projection of JMAP with a `stateChanged` subscription "that carries
hints, not data" (A9), served over `graphql-transport-ws` on a WebSocket and over GraphQL-over-SSE in
distinct-connections mode (A10), authorised when the stream is created and re-checked per event
[S api.md]. That fits the hub directly [I]: `graphql-transport-ws` is a third WebSocket subprotocol
beside `kin.v1` and `jmap`, and the `async-graphql` 7.2.1 (MIT OR Apache-2.0) subscription resolver
returns a `Stream` built from the hub's per-connection subscription to `t.{tenant}.a.{account}`. There
is no second realtime system; sealed data limits the resolver to ids and states, which is what the bus
carries anyway (`e2ee.md` 7.10).

### 5.12 Installed apps and Web Push (R15)

When no tab is open, a service worker cannot hold a socket; new-mail notification goes through JMAP
`PushSubscription` and the browser's push service, encrypted per RFC 8291 and signed with VAPID per RFC
9749 [S jmap.md]. Browsers require a visible notification for each push (`userVisibleOnly`) [R], so Web
Push is for "you have mail", not for silent sync; the service worker opens the sealed summary with the
ring key it holds [S e2ee.md 6.8]. The hub sends a Web Push for an account only when it has no live
connection for that account (or always, with a `Topic`, as the user prefers) [I].

---

## 6. How the interfaces fit each hosting mode (R21)

### 6.1 The mode matrix

The modes are those of the hosting brief; `cloud.md` names the first two `single` and `managed`/`ha`/
`multi` [S cloud.md 4.7].

| Mode | Who holds client connections | Bus between processes | Catch-up | Extra infrastructure for realtime | Notes |
|---|---|---|---|---|---|
| **(a) Box** (the Docker image; `cloud.md` `single`) | The Kin process: hub with WebSocket and SSE | In-process `broadcast` | Postgres | None | Default image and `docker run` |
| **(b) Cluster** (`managed`, `ha`, `multi`) | Every instance's hub; or instances with the `realtime` role | Postgres doorbell + sweep (`cloud.md`'s `backplane = "postgres"`) | Postgres | None | Balancer idle timeout above the heartbeat; no stickiness |
| (b′) Cluster, beyond the thresholds of 8.4 | Same | Valkey (managed on all three) or NATS (self-host) | Postgres | Valkey $9 to $15 a month | Application code unchanged |
| **(c) Serverless on AWS** | AppSync Events | None: functions publish to the edge after commit | Postgres via HTTPS calls | AppSync Events (usage-priced, $0 idle) | SSE from Event Functions only for tiny deployments or as `closeafter=state`; poll fallback |
| **(d) Azure** | Container Apps replicas running the hub (minimum one replica while users are online) | Postgres doorbell + sweep, or Azure Managed Redis | Postgres Flexible Server | None | Front Door in front kills SSE: use WebSocket there. Web PubSub adapter only for a Functions-only mode |
| **(e) DigitalOcean beyond a Droplet** | App Platform containers or Droplets behind a balancer | Postgres doorbell + sweep, or DO Valkey | DO Postgres | None | App Platform passes through Cloudflare; verify SSE there, prefer WebSocket |
| **(f) Hybrid**: tiny always-on mail edge, serverless HTTP | The always-on box (its hub, `realtime` role) | Functions publish doorbells to the box: Postgres `NOTIFY` (the box listens) or an authenticated internal `POST /internal/realtime/publish` | Postgres | None | The cheapest realtime with a serverless API: the box that must exist for port 25 also holds the sockets (6.3) |

So the application talks to two small interfaces, `Bus` (process to process) and `Edge` (process to
clients), and the mode picks implementations (8.1): box = `InProc` + `Hub`; cluster = `Postgres` (or
`Valkey`, `Nats`, `Amqp`, `SnsSqs`) + `Hub`; serverless = no bus + `AppSync` (or `ApiGw`, `WebPubSub`);
hybrid = `Postgres` or `HttpToHub` + `Hub` on the box. Handlers never know which: after a commit they
call `Realtime::changed(note)`, which is the `cloud.md` A8 rule ("handlers independent of transport")
applied to push.

### 6.2 Server-sent events on serverless platforms

| Platform (2026-11) | Longest stream | Cost of one held connection | Verdict |
|---|---|---|---|
| Lambda Event Function, on demand, response streaming through a function URL or API Gateway | 30 min (synchronous, since 2026-11-19) [V hosting-scratch] | Billed for wall-clock duration at its memory: 128 MB ARM is $0.0000133334 per GB-s → **$4.32 per connection-month** held 24/7, $1.44 at 8 h a day [V price list; arithmetic]; one concurrency unit per stream (default quota 1,000 per region [R]); keeps running after the client leaves [V] | Only for a handful of users, or as `closeafter=state` (one state change per request) with a 25-s ping |
| Lambda Web Functions | 15 min per request, "the timeout bounds the whole stream" [V] | Multi-concurrent; memory billed "for as long as the execution environment exists" ($0.0000036667 per GB-s), vCPU only when active [V] | Node.js and Python only [V], so not a target for Kin's Rust server today |
| Lambda Managed Instances | 30 min synchronous; 90 min asynchronous [V] | EC2 pricing; multi-concurrent [V] | A cluster on managed EC2 rather than serverless; `hosting.md`'s call |
| Lambda MicroVMs | 8 h, WebSocket and SSE [V hosting-scratch] | vCPU and memory per second [V price list] | Sandboxes; not evaluated |
| Azure Container Apps, consumption | Idle request timeout up to 30 min [V] | Active $0.000024 per vCPU-s and $0.000003 per GiB-s, idle rates lower; 180,000 vCPU-s and 360,000 GiB-s free a month [V] | Works as a small always-on hub: a 0.25 vCPU / 0.5 GiB replica is about $6 to $19 a month [I, arithmetic] |

The conclusion `cloud.md` reached independently holds: holding connections in classic functions is
hundreds of times dearer than in a managed connection service, so a serverless mode pushes through the
edge [S cloud.md 4.5]. I differ on which edge: AppSync Events rather than API Gateway WebSockets,
because it broadcasts to channels, costs a third per connection-minute, and allows 24-hour connections
(D10). JMAP requests then travel over HTTPS, which is what `client.md`'s HTTP transport already does.

### 6.3 The hybrid realtime edge

Mail needs a process listening on port 25 in every mode (`cloud.md` finding 4). In the hybrid mode that
box costs $4 to $6 a month and is idle most of the time; giving it the `realtime` role lets it hold
tens of thousands of sockets (5.4) while JMAP, GraphQL and jobs run as functions. Functions publish
doorbells after commit; the box's hub reads records from Postgres and pushes. It is cheaper than any
managed edge above a few hundred users and has no per-message charge; the cost is that the box is now
on the realtime path, so its restart drops sockets (clients resume).

---

## 7. End-to-end encryption and trust

### 7.1 What the bus and a managed edge still see

| Who | Sees | Mitigation |
|---|---|---|
| The bus (any adapter) | Subjects (tenant, account and document ids), cursors, timing, sizes of sealed awareness bodies, which instances subscribe to what | Opaque random ids, never addresses or names [S e2ee.md D25]; padded awareness (192 B) and batched records (≤ 4 flushes a second) [S collab.md] |
| A managed edge (AppSync, Web PubSub, IoT) | Client IP addresses, connection times, the token or authorizer result at connect, channel names, message sizes and timing; for sealed content, ciphertext only | Capability channel names (7.3); minimal claims in edge tokens; publish only doorbells or sealed records |
| Web Push services | Endpoint, timing, size | RFC 8291 encryption; content-free payloads [S e2ee.md 6.8] |
| Kin's own server | Everything above, plus ordering metadata it assigns | That is the stated sealed-mode trade-off [S collab.md 4.4] |

### 7.2 Why an untrusted bus cannot forge or reorder

Every stored record carries the sender device's Ed25519 signature and the relay's rolling chain hash;
clients verify both, keep the last `(seq, hash)` they saw, and refuse rollbacks [S collab.md 4.3.4,
D5]. So whatever the bus, edge or hub does:

- **Forgery** fails the signature check.
- **Reordering or dropping from the middle** breaks the chain; the client fetches the range from
  Postgres, whose answers are checked the same way.
- **Replay** is a duplicate `seq` with a known hash: dropped.
- **Withholding** is possible and only affects liveness; the 60-s client check and the sweep bound how
  long a dropped doorbell delays an update, and fork consistency means two clients cannot be shown
  different histories without detection once their records cross.
- **A forged `StateChange`** only causes a `/changes` call over authenticated HTTPS, which returns the
  truth.

The bus is therefore outside the trust boundary for integrity and confidentiality; it is trusted only
not to leak metadata, which no transport can promise.

### 7.3 Capability channel names for managed edges

Managed edges authorise at connect time and, at best, per channel through a handler. To avoid a second
policy store [I]:

- The client-visible channel for a subject is `kin/d/<base32(HMAC-SHA256(k_rt, tenant ‖ subject ‖
  access_epoch))[0..26]>` (AppSync allows 5 segments of 50 characters [V]).
- Kin returns channel names only after a Kith/Cedar decision, inside the authenticated JMAP session or
  the collab API.
- Revocation bumps the subject's `access_epoch` (for documents, the keyring lineage bump on removal
  [S collab.md 4.3.6] can serve), so the removed party's channel goes silent; the edge's connection is
  also closed when Kin can name it.
- Only Kin's functions may publish to record and state channels (IAM-authorised publish on that
  namespace); clients may publish only to awareness channels.

---

## 8. Recommendation

### 8.1 The interfaces

In `kin-core` (traits, subject grammar, in-memory fakes; no I/O), implementations in `kin-server`
behind cargo features, chosen at start-up by `KIN_BUS` and `KIN_EDGE`, following `conventions.md`
(native `impl Future` methods, enum dispatch instead of `dyn`, typed errors) [I]:

```rust
/// Dot-separated tokens, [a-z0-9_-]{1,64}, 2 to 6 tokens. Valid as a NATS subject,
/// an AMQP topic routing key and a Valkey channel; ids are opaque, never addresses.
///   t.{tenant}.a.{account}    JMAP state doorbell (cursor = account modseq)
///   t.{tenant}.d.{doc}        document records (cursor = seq)
///   t.{tenant}.w.{doc}        awareness (ephemeral; sealed body)
///   t.{tenant}.p.{principal}  control: session ended, device revoked, shares changed
///   t.{tenant}.x.{scope}      tenant-wide: directory, policy bundle
///   n.{node}                  node control: drain
pub struct Subject(/* validated */ Box<str>);
pub enum Filter { Exact(Subject), Prefix(Subject) } // "t.42.d." prefix; no client-chosen wildcards

pub enum NoteKind { Advanced, Awareness, Control }

pub struct Note {
    pub subject: Subject,
    pub cursor: u64,        // 0 for awareness and control
    pub kind: NoteKind,
    pub body: Bytes,        // empty for doorbells; sealed bytes only (e2ee.md D25)
    pub origin: NodeId,     // lets a node skip its own echo
}

pub struct Caps {
    pub max_body: usize,          // NOTIFY ~5 KiB after base64, others more
    pub interest_routing: bool,   // false for NOTIFY, fanout AMQP, SNS
    pub needs_listener: bool,     // true for NOTIFY: one session connection per process
}

pub enum Incoming { Note(Note), Lost { filter: Option<Filter>, why: LostWhy } } // reconnect, lag, failover

pub trait Bus: Send + Sync + 'static {
    fn caps(&self) -> Caps;
    /// At most once. Returns after handing the batch to a bounded local queue; never waits on the network.
    fn publish(&self, notes: Vec<Note>) -> impl Future<Output = Result<(), BusError>> + Send;
    /// Interest registration for this process; idempotent.
    fn subscribe(&self, f: Filter) -> impl Future<Output = Result<(), BusError>> + Send;
    fn unsubscribe(&self, f: Filter) -> impl Future<Output = Result<(), BusError>> + Send;
    /// One stream per process. `Lost` tells the hub to sweep the affected subjects.
    fn incoming(&self) -> impl Stream<Item = Incoming> + Send + 'static;
}

pub trait Edge: Send + Sync + 'static {
    /// Deliver to every connection subscribed to the subject (Hub: local sockets; AppSync: HTTPS publish).
    fn deliver(&self, n: &Note) -> impl Future<Output = Result<(), EdgeError>> + Send;
    /// End subscriptions or connections after a revocation.
    fn revoke(&self, r: Revocation) -> impl Future<Output = Result<(), EdgeError>> + Send;
    /// What a client needs to connect: the hub URL and subprotocols, or a managed edge's endpoint,
    /// token and capability channel names.
    fn connect_info(&self, p: &Principal, subs: &[Subject]) -> impl Future<Output = Result<ConnectInfo, EdgeError>> + Send;
}

pub enum AnyBus { InProc(InProc), Postgres(PgBus), Valkey(ValkeyBus), Nats(NatsBus), Amqp(AmqpBus), SnsSqs(SnsSqsBus) }
pub enum AnyEdge { Hub(Hub), AppSync(AppSyncEdge), ApiGw(ApiGwEdge), WebPubSub(WebPubSubEdge) }

/// What handlers call, after their transaction has committed.
pub struct Realtime { bus: Option<AnyBus>, edge: AnyEdge }
impl Realtime {
    pub fn changed(&self, n: Note) { /* box: edge; cluster: bus (and local edge); serverless: edge */ }
}
```

The hub (`Edge::Hub`) owns connections, the bounded queues of 2.5, `next_seq` per subscription, the
gap reads from Postgres (batched every 10 to 20 ms per instance), the sweep, heartbeats, and the Cedar
checks of 5.7. A conformance test suite in `kin-core` (9.3) runs against every adapter.

Settings [I]: `KIN_BUS=inproc|postgres|valkey|nats|amqp|sns-sqs` (default `inproc` for one process,
`postgres` when `KIN_ROLES` or the instance count says cluster), `KIN_BUS_URL_FILE`,
`KIN_EDGE=hub|appsync|apigw|webpubsub`, `KIN_REALTIME_PING_SECS=25`, `KIN_REALTIME_SWEEP_SECS=2`,
`KIN_REALTIME_MAX_CONNS`, and the role `realtime` in `kin serve --roles` [S cloud.md 4.5].

### 8.2 Defaults

- **Box:** `InProc` + `Hub`. Nothing to configure.
- **Cluster:** `Postgres` (batched `NOTIFY`, `synchronous_commit = off`, never in application
  transactions or triggers) + the 2-s sweep + `Hub` on every instance, or on instances with the
  `realtime` role. One listener connection per instance, direct, not through a transaction pooler.
- **Every mode:** clients check state at least every 60 s and on reconnect; hubs re-authorise every
  5 min; heartbeats every 25 s.

### 8.3 Adapters to build, in order

| # | Adapter | Why now | Effort [I] |
|---|---|---|---|
| 1 | `InProc` bus + `Hub` edge (WebSocket `jmap` and `kin.v1`, SSE event source and document stream) | Box mode, the image | The bulk of the work |
| 2 | `Postgres` bus (notifier, listener, sweep) | Cluster mode on all three clouds with nothing added | Small |
| 3 | `Valkey` bus (`redis` crate; `SSUBSCRIBE` on cluster mode) | First scale step, managed everywhere | Small |
| 4 | `AppSync` edge (signed HTTPS publish, capability channels, Lambda or OIDC authorizer) | AWS serverless mode (c), if `hosting.md` keeps it | Medium |
| 5 | `Nats` bus (`async-nats`) | Self-hosted clusters | Small |
| 6 | `Amqp` bus (`lapin`; topic exchange `kin.rt`, exclusive server-named queue per instance, bindings per subject, `x-max-length`, TTL) | The owner's request; RabbitMQ, Amazon MQ, LavinMQ users | Small |
| 7 | `SnsSqs` bus (per-instance queue, janitor, raw delivery) | The owner's request; `cloud.md` exposes `backplane = "sqs"` | Medium |
| 8 | `ApiGw`, `WebPubSub` edges; Service Bus bus; Centrifugo edge | Only when someone needs them | Medium each |

`cloud.md` offers `backplane = "sqs"` on AWS `ha`. I would keep the Terraform variable but default it
to `postgres` everywhere and list `valkey` before `sqs`: on AWS, ElastiCache Valkey t4g.micro
($9.34 a month) is cheaper to run than per-instance SQS queues are to manage, and has lower latency.

### 8.4 When to move from one to the next

Estimates to be confirmed by the load tests of section 9 [I]:

| From → to | Move when any of these holds |
|---|---|
| InProc → Postgres | A second instance exists (rolling deploys, failover) |
| Postgres → Valkey or NATS | More than about 10 instances (each receives every doorbell); more than about 1,000 notifier transactions or 5,000 doorbells a second in total; notifier p99 above 20 ms; `pg_notification_queue_usage()` above 1%; or the database is the bottleneck for other reasons |
| Valkey single node → sharded or NATS cluster | Above roughly 100,000 messages a second, or when one node's failure must not delay doorbells by the sweep interval |
| Hub everywhere → `realtime` role on dedicated instances | Deploys of API instances drop too many sockets, or more than about 50,000 connections per instance |
| Bus → router with affinity for large documents | A document regularly has more than 50 concurrent sessions, or bus deliveries exceed about 50,000 a second |
| Own hub → managed edge | Only for scale-to-zero (serverless mode), or for an operator who wants no long-lived compute. It is never cheaper at steady load (8.6) |

### 8.5 Is a managed WebSocket service worth supporting for scale-to-zero?

- **AppSync Events: yes**, as the edge of an AWS serverless mode. It holds connections at $0.0035 per
  connection-month while compute is at zero, broadcasts to channels, takes OIDC or Lambda
  authorizers, and has no hourly floor. Idle cost for 100 users connected 8 hours a day is about $0.12
  a month plus operations. It does not save money against an always-on hub; it is what makes a
  zero-instance mode possible at all.
- **API Gateway WebSockets: only if needed.** It is the managed way to carry RFC 8887 itself
  (`$default` route to a function), but it costs $0.0108 per connection-month, closes connections
  after 2 hours, and fans out one `POST /@connections` per recipient, with the subscription registry in
  Kin's database.
- **Azure Web PubSub: not now.** $48.30 a month per 1,000 connections, billed while allocated, against
  about $6 to $19 for one Container Apps replica running the hub. Build the adapter only if an Azure
  Functions-only mode is ever wanted. Event Grid's MQTT broker ($29.20 per 10,000 sessions a month) is
  the cheaper Azure option if one is needed.
- **DigitalOcean: nothing to support.**

### 8.6 Cost table

Workload profile [I]: N connections open all month; each receives 3,000 messages a month (100 a day, at
most 2 KB, which is one billing unit on every service), sends 300, and causes 1,000 server publishes
(average fan-out 3). Service charges only; data transfer is listed separately below. Arithmetic in
Appendix B.

| Option | 100 connections | 10,000 | 1,000,000 |
|---|---|---|---|
| **AWS AppSync Events** | $0.79 | $79 | $7,936 |
| AWS IoT Core (MQTT over WSS) | $0.78 | $78 | $7,096 |
| AWS API Gateway WebSocket (+ Lambda glue) | $1.44 | $144 | $13,911 |
| AWS Lambda holding SSE (Event Function, 128 MB ARM, 24/7) | $432 | $43,203, and 10× the default concurrency | not feasible ($4.3 M) |
| **AWS, Kin's hub** (EC2 + NLB) | $0 extra in the box | $0 to $18 (NLB when clustered) | about $190: 5 × `t4g.medium` $122.65 + NLB $16.43 + 10 NLCU $43.80 + 2 zone addresses $7.30 |
| Azure Web PubSub | $48.30 (1 Standard unit) | $483 (10 units) | $60,000 (1,000 Premium P2 units; P2 unit price assumed equal to P1's $2.00) |
| Azure Event Grid MQTT | $29.20 (1 TU) | $71.20 | $7,219 (100 TU; above the default 40) |
| **Azure, Kin's hub** (Container Apps or VMs + Standard LB) | $0 extra | $0 to $18.25 | about $180: 5 × `B2pls_v2` $122.65 + Standard LB $18.25 + data processed ~$37.50 |
| **DigitalOcean, Kin's hub** (Droplets + balancer) | $0 extra | $12 (one regional HTTP node, ≤ 10,000 connections) | about $150 to $165: 5 × 4 GiB Droplets $120 + 2 or 3 network balancer nodes $30 to $45 |
| Cloudflare Durable Objects (comparison) | a few dollars | a few dollars | roughly $100 to $300 [I, not modelled in detail] |

Data transfer out at a million connections is 3 TB (120-s heartbeats) to 7.5 TB (30-s heartbeats) a
month: about $270 to $680 at $0.09 per GB on AWS and similar on Azure ($0.087 [S cloud.md]); on
DigitalOcean it falls inside the five Droplets' pooled allowance (5 × 4 TB [S cloud.md]). Managed edges
also bill data transfer [R].

Self-hosted capacity check at a million connections [I]: 14 KB × 1 M = 14 GB of connection memory
across five 4 GiB instances (about 19 GB usable); heartbeats at 25 s are 8,000 pings a second per
instance, and 3 billion deliveries a month average 230 a second per instance, both small. Burstable
instances have no headroom for bursts; three 8 GiB general-purpose instances are the safer choice at
similar cost.

---

## 9. Testing

### 9.1 Load testing

| Tool | Version, licence | Use |
|---|---|---|
| Own Rust harness (Appendix A's `wsbench`, extended) | — | 10^5 to 10^6 WebSocket and SSE connections from several source addresses (one address is limited to the ephemeral port range: 16,384 on macOS here [M]); per-connection memory, fan-out latency from commit to receipt, reconnect storms |
| k6 | v2.4.0, AGPL-3.0 [V] | Scripted WebSocket and HTTP scenarios; used as a tool, not distributed |
| Artillery | 2.0.34, MPL-2.0 [V] | Same, with built-in WebSocket and Socket.IO engines [R] |
| goose | 0.19.2, Apache-2.0 [V] | Rust HTTP load (the POST and SSE side) |
| Toxiproxy | v2.13.0, MIT [V] | Latency, bandwidth caps, resets and blackholes between hub, bus and Postgres |

Targets for CI on a fixed runner [I]: commit-to-client p99 under 150 ms in cluster mode at 10,000
connections; memory per idle TLS WebSocket under 20 KB and per SSE stream under 40 KB; no unbounded
growth with a client that reads at 1 KB a second.

### 9.2 Chaos cases

| Case | Expected behaviour |
|---|---|
| An instance dies mid-broadcast | Its clients reconnect elsewhere and catch up from their cursors; other instances' clients miss nothing (their records come from Postgres) |
| The listener connection drops, or Postgres fails over | `Incoming::Lost`; re-`LISTEN`; sweep with a 120-s window; no update later than one sweep interval plus reconnect |
| The bus partitions (Valkey or NATS unreachable) | Hubs fall back to sweeping every 2 s; latency degrades, nothing is lost |
| A doorbell is dropped | The next doorbell, the sweep or the client's 60-s check delivers it |
| A doorbell is duplicated or reordered | No duplicate or out-of-order record reaches a client |
| The `NOTIFY` queue fills (a stuck listener) | Notifier transactions fail and are counted; application writes are unaffected; the sweep carries on; alert at 1% |
| A slow client | Its queue coalesces or gaps, then it is closed at the deadline; server memory stays flat |
| Reconnect storm after a deploy or an edge failure | Jittered backoff spreads reconnects; catch-up reads stay within the database's budget |
| A token expires, or a share is revoked mid-session | Closed with 1008, or `unsubscribed{revoked}`, within the re-check bound |
| A malicious hub or bus forges, reorders or replays a record | Clients reject it (signature, chain hash) and raise an alert |

### 9.3 Property and model tests

- **Bus conformance suite** (`kin-core`, run against every adapter in CI with containers, as
  `conventions.md` 2.4 does for Postgres and the bucket): exact and prefix filters, body limits,
  `Lost` on reconnect, lag behaviour, no cross-tenant delivery.
- **Ordering and catch-up property** (`proptest` 1.12.0): for any interleaving of appends from k
  clients, any schedule of bus faults (drop, duplicate, reorder, delay, generated by a seeded
  `FaultyBus` wrapper), disconnects and compactions, every client ends with exactly the committed
  sequence 1..head, in order, with matching chain hashes and equal CRDT state; and catching up by
  `read since` from any cursor yields the same as staying subscribed.
- **Deterministic network simulation** of hubs, bus and a fake Postgres with `turmoil` 0.7.2 (MIT) or
  `madsim` 0.2.34 (Apache-2.0) [V], so a failing seed replays exactly.
- **Concurrency** in the hub's queues with `loom` 0.7.3 (MIT) or `shuttle` 0.9.10 (Apache-2.0) [V];
  failpoints with `fail` 0.5.1 [V]; a small `stateright` 0.31.0 model of the revocation protocol [V].

---

## 10. Consistency with the sibling reports

| Report | Point | Here |
|---|---|---|
| `collab.md` D18, 4.3.3, 4.3.10 | Stateless relay; Postgres assigns order; HTTP binding first, WebSocket second; bus carries hints; awareness on the bus only | Agree. The WebSocket binding is `kin.v1`'s binary half (5.10). collab's "NOTIFY or a bus adapter" becomes "batched NOTIFY plus sweep", because unbatched `NOTIFY` per append would serialise every append's commit (3.2) |
| `client.md` decision 6 | WebSocket (RFC 8887, cookie, `Origin` check) when offered, POST + SSE otherwise | Agree; `kin.v1` is offered first and keeps RFC 8887 text frames unchanged |
| `jmap.md` D10 | All three push transports | Agree |
| `kith.md` 4.5, 6.2 | 15-minute token staleness; backend-for-frontend cookie | Agree; sockets are re-authorised every 5 minutes and on control events (5.7) |
| `e2ee.md` D25 | The bus carries ids and state strings only, never content or keys | Agree, with one refinement it already implies: sealed awareness bodies travel on the bus because nothing else stores them; document records are not inlined on the bus (the hub reads them from Postgres) |
| `cloud.md` S5, A17, `backplane` | Postgres `LISTEN/NOTIFY` by default; keepalive ≤ 30 s; `"sqs"` option on AWS `ha` | Agree on the default and keepalive; I would list `valkey` before `sqs` (8.3). cloud's serverless view (push through a managed WebSocket service) matches, with AppSync Events instead of API Gateway (6.2) |
| `inspiration.md` 5.4 | Push hints, then pull by state | Agree |
| `api.md` A9, A10 | GraphQL `stateChanged` subscription carries hints; `graphql-transport-ws` and GraphQL over SSE | Agree; both ride the same hub (5.11) |
| `versioning.md` 10.5 | Version commits are ordinary state changes; the backplane carries `(account, modseq)` hints | Agree |

---

## 11. Risks, assumptions, open questions

### Risks

1. **`NOTIFY` misuse.** One trigger or handler that calls `NOTIFY` inside a write transaction brings
   back the Recall.ai failure. Enforce in code review and with a test that fails if any application
   transaction holds the notify lock (`pg_locks` on class 1262, object 0).
2. **The sweep needs short write transactions.** A write transaction longer than the 10-s window could
   commit an `updated_at` older than the window and be missed until the client's 60-s check. Set
   statement and idle-in-transaction timeouts on the write path.
3. **Managed-edge lock-in.** The AppSync adapter brings AWS-specific authorisation and channel naming;
   keep it behind `Edge` and the capability scheme of 7.3.
4. **App Platform and SSE.** Unverified; test before recommending SSE there.
5. **Heartbeat egress** at very large scale (8.6).
6. **Benchmark limits.** One machine, macOS, loopback, client and server competing for the same cores,
   RSS under macOS memory compression. Linux numbers on a 2-vCPU VM will differ; rerun in CI.
7. **AppSync Events billing details.** I counted publishes, deliveries, connects and subscribes as
   operations from the price list's single meter; the exact definition was not re-read today [R].

### Assumptions

- Postgres is present in every mode, including serverless (as `collab.md` assumes).
- The engine is a single leader tab per browser profile [S client.md], so one socket per user agent.
- Kin is Apache-2.0 and bundles no broker; brokers are operator-run or managed services.
- A month is 30 days for connection-minute arithmetic.

### Open questions for the owner

1. Should the first cluster release ship only the Postgres bus, with Valkey next, or do you want the
   AMQP or SNS+SQS adapter you mentioned in the first release regardless of need?
2. Is an AWS serverless mode with AppSync Events as the realtime edge wanted, or is the hybrid mode
   (always-on mail box holding the sockets) enough? (`hosting.md` decides the modes.)
3. Third-party browser apps on the realtime API: allow them (single-use tickets), or only first-party
   and native clients?
4. Large read-only audiences on a document (public links with hundreds of viewers): in scope for v1?
   They are the case that would justify a router with affinity.

### Needs more research

- PostgreSQL's notify lock after version 19: whether the lock is removed in 20 (the comment in
  `async.c` sketches how).
- AppSync Events' exact operation accounting, custom domains, and Lambda authorizer caching.
- SSE through DigitalOcean App Platform and through CloudFront in front of function URLs.
- Container Apps idle-billing thresholds for a replica holding only heartbeats.

---

## 12. Sources and verification

All [V] items were read today from the saved copies named; URLs from `scripts/l1.txt` to `l4.txt` in
the scratch directory.

| Topic | Source (URL) | Saved as | Status |
|---|---|---|---|
| Postgres NOTIFY and LISTEN | https://www.postgresql.org/docs/current/sql-notify.html, .../sql-listen.html | `dl/pg-notify.*`, `dl/pg-listen.html` | V |
| Postgres versions | https://www.postgresql.org/versions.json | `dl/pg-versions.json` | V |
| PG 19 release notes | https://www.postgresql.org/docs/19/release-19.html | `dl/pg-release-19.*` | V |
| `async.c` (18, 19, master) | raw.githubusercontent.com `postgres/postgres` | `dl/pg-async-*.c` | V |
| Commit 282b1cde | https://github.com/postgres/postgres/commit/282b1cde9dedf456ecf02eb27caf086023a7bb71 | `dl/pg-commit-282b1cde.patch` | V |
| Recall.ai NOTIFY post | https://www.recall.ai/blog/postgres-listen-notify-does-not-scale | `dl/recall-notify.*` | V |
| PgBouncer features | https://www.pgbouncer.org/features.html | `dl/pgbouncer-features.html` | V |
| Azure PG logical replication | https://learn.microsoft.com/en-us/azure/postgresql/flexible-server/concepts-logical | `dl/az-pg-logical.*` | V |
| DigitalOcean PG, Valkey, Kafka, LB, App Platform | https://docs.digitalocean.com/products/... (index.html.md pages) | `dl/do-*.md` | V |
| Valkey pub/sub, streams, config; Redis licence | valkey-io/valkey-doc, valkey.conf; redis/redis LICENSE.txt | `dl/valkey-*`, `dl/redis-LICENSE.txt` | V |
| NATS docs | nats-io/nats.docs (websocket, configuration, pubsub, jetstream) | `dl/nats-*.md` (release-note pages returned 404) | V |
| RabbitMQ docs | rabbitmq/rabbitmq-website (exchanges, queues, quorum, streams, configure, web-mqtt, web-stomp, amqp, mqtt) | `dl/rmq-*.md` | V |
| LavinMQ, Centrifugo, Mercure, Soketi, Sockudo, Hocuspocus, y-sweet, y/hub, PartyServer, automerge sync server, Loro protocol, Supabase Realtime and ETL, Plane, EMQX, Mosquitto, Redpanda | GitHub READMEs and licence files | `dl/*-README.md`, `gh/*.LICENSE`, `gh/_releases.txt` | V |
| AWS quotas and docs (API Gateway, AppSync Events, IoT, SQS, SNS, EventBridge, ALB, NLB, CloudFront, Amazon MQ, Kinesis) | docs.aws.amazon.com (`.md` pages) | `dl/aws-*.md` | V |
| AWS prices | AWS price list bulk API, us-east-1 offers (publication dates 2026-09-11 to 2026-11-21) | `aws/*.json` | V |
| Lambda timeouts, Web Functions, MicroVMs, streaming | aws.amazon.com blogs and What's New (2026-09-09, 2026-10-12, 2026-11-19), docs.aws.amazon.com/lambda | `scratch-hosting/txt/lambda-*.txt`, `doc-web-functions*.txt` | V hosting-scratch |
| Azure Web PubSub, SignalR, Service Bus, Event Grid, App Gateway, Front Door, Load Balancer, Container Apps, Redis retirement | learn.microsoft.com | `dl/az-*`, `scratch-hosting/agent-azure/*.md` | V |
| Azure prices | https://prices.azure.com/api/retail/prices (eastus) | `az/*.txt` | V |
| Cloudflare Durable Objects pricing, limits, WebSockets | developers.cloudflare.com | `scratch-hosting/agent-docf/cf-do-*.md` | V hosting-scratch |
| RFC 6455, 8441, 9220 | rfc-editor.org | `dl/rfc*.txt` | V |
| WebTransport, EventSource, WebSocket support | Fyrd/caniuse features-json; datatracker API | `dl/caniuse-*.json`, `dl/dt-webtrans-*.json` | V |
| axum, tungstenite, fastwebsockets | GitHub CHANGELOGs, sources, READMEs | `dl/axum-*`, `dl/tungstenite-*`, `dl/fastwebsockets-README.md` | V |
| Crate versions and licences | https://crates.io/api/v1/crates/NAME | `crates/*.json` | V |
| async-graphql | crates.io | `scratch-api/web/crate_async-graphql*.json` | V |
| Figma's multiplayer design | figma.com/blog/how-figmas-multiplayer-technology-works | via `client.md` | S |
| Default Lambda concurrency quota, Web Push `userVisibleOnly`, synchronous_commit per transaction, RDS logical replication, NLCU definition, typical latencies | — | — | R |

---

## Appendix A. Measurements

Harness: `/private/tmp/claude-501/-Users-carter--claude-spares-spare-pbbIBp/5a86cad3-677d-434a-9f38-720ddc5b6695/scratchpad/research/scratch-realtime/wsbench/`
(`src/bin/server.rs`, `client.rs`, `fanout.rs` from the first agent; `sseserver.rs`, `sseclient.rs`,
`run_sse.sh`, `run_sse2.sh` added today; `run.sh`). Rust release build; `axum` 0.8.9 (`tokio-tungstenite`
0.29), `tokio-tungstenite` 0.30 in the client, `tokio` 1.54, `rustls` 0.23 with `ring`, `hyper` 1.
Machine: Apple M4 Max, 16 cores, 64 GB, macOS (Darwin 27.2); server and client on the same machine over
loopback, four listening ports; `ulimit -n` 1,048,576; ephemeral ports 49152 to 65535.

Method: start the server, record RSS; open N connections; wait for all, then 4 s; RSS again
(per-connection = delta / N); publish 50 messages of 200 bytes as fast as possible (burst), then 300 at
20-ms intervals (paced); the server counts frames written. Fan-out uses one `broadcast` channel
(capacity 2,048) and one task per connection; the WebSocket server sends each message with
`sink.send` (write and flush); the SSE server pre-encodes `data: ...\n\n` once and streams the shared
`Bytes` through `Body::from_stream`, with a 15-s keep-alive comment.

Raw results (`wsbench/results.txt`, `results_tls.txt`, `results_sse.txt`, `results_fanout.txt`):

```
mode=plain tuned=1 conns=14223 rss_base_kb=3424 rss_idle_kb=89424 per_conn_bytes=6191
subs=14223 n=50 size=200 gap_us=0 written=711150 lagged=0 elapsed_ms=1302 writes_per_sec=545909
subs=14223 n=300 size=200 gap_us=20000 written=4266900 lagged=0 elapsed_ms=12480 writes_per_sec=341882
mode=plain tuned=0 conns=3271 rss_base_kb=3424 rss_idle_kb=431712 per_conn_bytes=134077
subs=3271 n=50 size=200 gap_us=0 written=163550 lagged=0 elapsed_ms=289 writes_per_sec=564525
subs=3271 n=300 size=200 gap_us=20000 written=981300 lagged=0 elapsed_ms=6800 writes_per_sec=144306
mode=tls tuned=1 conns=12000 rss_base_kb=4080 rss_idle_kb=169472 per_conn_bytes=14113
subs=12000 n=50 size=200 gap_us=0 written=600000 lagged=0 elapsed_ms=1320 writes_per_sec=454369
subs=12000 n=300 size=200 gap_us=20000 written=3600000 lagged=0 elapsed_ms=30520 writes_per_sec=117954
mode=sse conns=12000 rss_base_kb=3328 rss_idle_kb=380192 per_conn_bytes=32159
subs=12000 n=50 size=200 gap_us=0 written=600000 lagged=0 elapsed_ms=201 writes_per_sec=2977604
subs=12000 n=300 size=200 gap_us=20000 written=3600000 lagged=0 elapsed_ms=7042 writes_per_sec=511177
conns=12000 idle4s per_conn=32153; idle20s per_conn=32484; after one event 32485; after burst 33957
subs=12000 n=50 size=200 gap_us=0 written=600000 lagged=0 elapsed_ms=125 writes_per_sec=4797286
fanout subs=10     deliveries_per_sec=6687977
fanout subs=1000   deliveries_per_sec=4994881
fanout subs=10000  deliveries_per_sec=5637107
fanout subs=100000 deliveries_per_sec=7969396
```

Notes:

- "tuned" = 4 KiB read and write buffers, 256 KiB maximum write backlog, 1 MiB maximum message and
  frame. "untuned" = `tungstenite` defaults.
- The plain tuned run stopped at 14,223 of 20,000 connections and the untuned run at 3,271: the client
  exhausted the 16,384 ephemeral ports of one source address (the second run also inherited TIME_WAIT
  sockets from the first). These are limits of the harness, not of the server.
- One SSE run showed RSS falling to 5.3 KB per stream after the paced phase; a second run with more
  sampling points did not reproduce it, so I attribute it to macOS memory compression and report 32 KB.
- In the paced phases the target rate (all subscribers, one message every 20 ms) was 600,000 to
  711,000 deliveries a second; every server fell behind it, so the paced figures are capacities on this
  machine with the client competing for the same cores.

## Appendix B. Cost arithmetic

Connection-month = 43,200 minutes. Per connection: 3,000 deliveries, 300 client messages, 1,000 server
publishes (fan-out 3), reconnects: 360 a month at a 2-hour cap, 30 at 24 hours.

- **API Gateway WebSocket:** connection 43,200 × $0.25/10^6 = $0.0108; messages (3,000 + 300) ×
  $1/10^6, $0.80/10^6 above a billion a month; Lambda for `$connect`, `$disconnect` and routes (1,020
  invocations at $0.20/10^6 plus 10 ms at 128 MB) and for `@connections` posts (3,000 × 10 ms at 128 MB
  × $0.0000133334 per GB-s). N = 10^6: $10,800 + $2,840 + $271 = $13,911.
- **AppSync Events:** connection 43,200 × $0.08/10^6 = $0.003456; operations 3,000 + 1,000 + 300 + 30
  connects + 150 subscribes = 4,480 × $1/10^6. N = 10^6: $3,456 + $4,480 = $7,936.
- **IoT Core:** connection as AppSync; messages 4,300 × $1/10^6 (first billion), $0.80 (next four
  billion). N = 10^6: $3,456 + $3,640 = $7,096.
- **Lambda SSE:** 2,592,000 s × 0.125 GB × $0.0000133334 = $4.32 per connection-month, plus 1,440
  stream restarts at $0.20/10^6.
- **Azure Web PubSub:** ⌈N/1,000⌉ units × $1.61 × 30 (Standard, up to 100 units); above that Premium
  P2 at $2.00 × 30 per unit (assumed). Deliveries stay inside the free 1 M messages per unit-day.
- **Event Grid MQTT:** ⌈N/10,000⌉ TU × $0.04 × 730 h; operations (deliveries + publishes + client
  messages) above 1 M × $1/10^6. N = 10^6: $2,920 + $4,299 = $7,219.
- **Self-hosted at 10^6:** compute and balancer prices from `cloud.md` 3 [S]: `t4g.medium` $24.53,
  `B2pls_v2` $24.53, DigitalOcean 4 GiB $24.00 a month; NLB $16.43 + $0.006 per NLCU-hour, 10 NLCU for
  a million active flows (100,000 per NLCU [R]); Azure Standard LB $18.25 + $0.005 per GB; DigitalOcean
  network balancer $15 a node [V].
- **Egress at 10^6:** deliveries 3,000 × 0.5 KB average = 1.5 TB; heartbeats 10^6 × (2,592,000 s /
  interval) × ~70 B on the wire = 6.0 TB at 30 s, 3.0 TB at 60 s, 1.5 TB at 120 s.
