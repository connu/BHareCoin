# Lecture 7 — The API and the Explorer

*Code: `src/http.ts`, `public/index.html`, `src/main.ts`.*

The shortest lecture, because this layer contains no blockchain ideas at all —
and *that* is the idea worth teaching.

## Interfaces are not the system

Strip the project to its skeleton and you get three layers with a strict
dependency direction:

```
core        block, pos, transaction, blockchain, wallet, pool   ← all the rules
network     p2p                                                 ← node ↔ node
interface   http + UI                                           ← human ↔ node
```

The interface layer can *read* anything but can *change* the world in exactly
three ways: create a transaction, toggle minting, add a peer — each a thin
call into core functions that do their own validation. There is no
`POST /addBlock`, no `PUT /balance`. If you deleted `http.ts` entirely, the
blockchain — minting, gossiping, validating — would run on, blind but intact.
When someone says "I used the blockchain from a website," they mean a web page
talked to *some node's* interface layer. The chain never met the browser.

`http.ts` itself is deliberately boring Node: no framework, a hand-rolled
router (`seg1`/`seg2` from the path), a body reader that treats malformed JSON
as an empty request rather than a crash — the same "garbage is routine" reflex
as the p2p layer, because this too is a trust boundary. It binds to
`127.0.0.1`, and that matters more here than anywhere: **this API controls the
wallet**. Anyone who can `POST /transactions` can spend this node's coins —
there's no authentication, because localhost *is* the authentication. Exposing
this port to a network would be handing out your private key with extra steps.
Real systems separate the two concerns: a *node* API (public, read/relay) and
a *wallet* API (local, locked, or air-gapped entirely).

The explorer (`public/index.html`) is similarly honest: ~100 lines of vanilla
JS that polls five GET endpoints every two seconds and re-renders. No build
step, no framework, view-source-able. A real block explorer (etherscan and
friends) is the same animal grown up — a node plus an indexing database plus a
website — and carries the same caveat: it *displays* a node's view; it is not
evidence. The chain is the evidence; anyone can check it, which is the whole
point of the last six lectures.

`main.ts` is the assembly diagram — read it as one: construct pool → chain →
wallet → p2p → interfaces, wire the minting loop (one `setInterval`, one
lottery ticket per second, broadcast on win), connect explicit peers, print
the address. Every object gets its dependencies handed to it; nothing reaches
out for globals. That's why the e2e test could spin up two whole nodes in one
process tree without them tangling.

## Exercises

1. Add `GET /supply`: total coins in existence. One line of core, one route.
   Then the professor's twist: compute what it *should* equal from the chain
   height alone, assert they match, and explain why that invariant holds.
2. Add `GET /transaction/:id` — search every block's `data` for the id and
   return the transaction plus the block it confirmed in. Which existing
   endpoint did you crib the routing pattern from?
3. The UI polls. Sketch the push version: which existing message in `p2p.ts`
   already carries exactly the event the browser wants, and why should the
   browser *still* not be a p2p peer? (What would it have to hold, and
   validate, to be one?)
4. Security drill: list every route in `http.ts` and label it READ or MUTATE.
   For each MUTATE, name the worst thing a malicious caller on localhost could
   do with it, and which core-layer check (if any) bounds the damage.
