# Lecture 6 — Peer-to-Peer Networking

*Code: `src/p2p.ts`.*

Everything before this lecture ran on one machine and, frankly, a database
would have done the job better. Decentralization is the *only* reason
blockchains exist, and it arrives exactly here: independent nodes, each holding
the whole chain, each validating everything, none in charge, agreeing anyway.

## No servers, only gossip

There is no coordinator to consult and no broadcast tower: every node talks
only to its own peers. So information spreads the way rumors do — I tell my
peers, they tell theirs — which computer science calls **gossip** (or,
tellingly, *epidemic*) **protocols**. News reaches N nodes in roughly log(N)
hops. Bitcoin moves blocks planet-wide in seconds with nothing fancier.

Our entire wire protocol is five message types (see `handleMessage`):

```
QUERY_LATEST         → what's your newest block?
QUERY_ALL            → send me your whole chain
RESPONSE_BLOCKCHAIN  ← one block, or a whole chain
QUERY_POOL           → what's waiting in your pool?
RESPONSE_POOL        ← pending transactions
```

That's it. No login, no identity, no "trusted peer" flag — because *nothing a
peer says is believed anyway*. Read `initConnection`: the first thing a new
connection does is exchange `QUERY_LATEST` + `QUERY_POOL`, and everything
after that funnels through the same validation front doors you already know.

## The sync algorithm

`handleBlockchainResponse` is the brain of the file — three cases, each one a
deliberate decision. A peer claims a newer tip than ours:

1. **It extends our tip directly** (`previousHash === ourLatest.hash`):
   validate, append via `addBlock`, and **re-broadcast to our own peers** —
   that relay line is the epidemic; delete it and gossip dies at radius one.
2. **It's ahead, but we only received the tip** and can't connect it: reply
   `QUERY_ALL`. We might be one block stale or a thousand — we don't know, so
   ask for everything. (Lazy but correct; production nodes negotiate exactly
   the missing range — see exercise 3.)
3. **We received a whole chain**: hand it to `replaceChain`, where it gets
   re-validated from genesis and adopted only if it beats ours on cumulative
   difficulty (lecture 2). Fork choice is the *last* line of defense, and note
   it's local math, not negotiation — no voting, no leader. Consensus here is
   the emergent result of every node applying identical rules to whatever
   reaches it. Nodes may disagree for seconds; the rules guarantee they
   converge.

And if the peer's tip is *behind* ours? We do nothing at all. No correction, no
push. They'll ask someone eventually. This laziness matters: a node that
responds to "you're behind" with unsolicited data is a node that can be tricked
into spraying traffic — see exercise 4.

The pool follows the same pattern in miniature (`handlePoolResponse`): each
incoming transaction must pass `addTransaction`'s full gauntlet; only if
something was genuinely *new* do we re-broadcast. That guard isn't just
politeness — re-broadcasting already-known data is how you build an infinite
echo loop between two peers.

## The trust boundary — the real lesson of this file

Every byte entering `handleMessage` was composed by software you don't
control, possibly malicious, and arrives as a string off a socket. Watch the
paranoia sequence: `JSON.parse` inside try/catch (garbage is *routine*, drop
it, never crash — a node that crashes on bad input can be shot down with one
message); shape-check before touching fields (`isValidBlockStructure` — a
"block" missing a `hash` field would explode property accesses everywhere);
*then* full semantic validation before any state changes. Structure, then
semantics, then state. In that order, always.

Here's the payoff question: what *can* a malicious peer actually do to you?
They control the wire completely — and it buys them almost nothing. Fake
blocks fail validation. Fake chains lose fork choice or fail replay. Fake
transactions fail signatures. What's left is only **withholding**: a peer can
refuse to tell you things, and if *all* your peers collude to feed you a
starved view of the world (an **eclipse attack**), your node lives in a
bubble — validating perfectly, seeing only what its captors allow. Validation
is airtight against forgery and helpless against isolation; that's why peer
*diversity* is a security parameter in real networks, not an ops detail.

Which explains this project's deliberately spartan choices (also our safety
promises to you): bind to `127.0.0.1` only, and **zero peer discovery** — this
node connects only where you explicitly point it (`PEERS` env or
`POST /peers`). Real nodes must discover strangers, and that's precisely where
eclipse attacks, address-book poisoning, and DoS live. We keep the interesting
part (gossip + sync + validation) and amputate the dangerous part
(talking to the open internet).

What else production adds that we skip: rate limiting and peer scoring/banning
(we'd accept a firehose politely), checksums and size caps on messages,
compact-block relay (send tx *ids*, not bodies — peers mostly have the bodies
already), encrypted transports, and NAT traversal. All engineering, no new
ideas — which is exactly why they're skippable in a teaching chain.

## Exercises

1. Kill node 2, let node 1 mint five more blocks, restart node 2 with `PEERS`
   set. Reconstruct from both consoles the exact message sequence that
   re-synced it — then find the line in `handleBlockchainResponse` that made
   it a whole-chain transfer rather than one block.
2. The relay in case 1 re-broadcasts to *all* peers — including, wastefully,
   whoever just sent it. Trace why this can't loop forever anyway. (Which
   early-return in `handleBlockchainResponse` acts as the loop-breaker?)
3. Design (prose) `QUERY_RANGE {from, to}` replacing our ask-for-everything
   sync. What new validation does a *partial* chain response need that a full
   one didn't? (Careful: its first block's parent isn't genesis.)
4. Nodes never push corrections to lagging peers. Suppose they did: on seeing
   a lower tip, immediately send the full chain. Two colluding peers now have
   a cheap amplification attack against a third — spell it out.
5. Eclipse attack drill: you run the only two peers of victim node V, which
   holds a 30-block chain. Can you make V adopt a fake 40-block chain minted
   from your near-zero-stake address? Walk each defense — which one kills the
   attack, and what would you *additionally* need to control for it to
   succeed? (This is why lecture 2 called cumulative difficulty, not length,
   the fork-choice metric.)
