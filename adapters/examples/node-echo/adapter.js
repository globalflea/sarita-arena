// Copyright (c) 2026 the Sarita project authors
//
// A Sarita Arena protocol adapter in plain JavaScript: the same service as the Rust adapters, loaded at start-up
// from the schema itself (proto/sarita/arena/adapter/v1/adapter.proto), with no code generation step. Each part of
// the protocol is written out by hand, to show what an adapter in any language has to do:
//
//   - listen on the endpoint Arena names in ARENA_ADAPTER_SOCKET (a Unix domain socket path, or host:port);
//   - per session: Hello -> Welcome, Configure -> Ready, then the run, then Finish -> Bye;
//   - number every message it sends (seq 1, 2, 3, ...) and stamp it with its own clock (at_us);
//   - answer every Ping with a Pong at once;
//   - answer every request (Deliver with an id) with exactly one Response: here, an echo of the request;
//   - send one Event of type "Tick" to a mock whose config has `tickAfterMs: n`, n ms after the first message the
//     run delivers (not after Ready: nothing should reach the run before the scenario's first rule).
//
// It declares only REQUESTS and EVENTS: Arena then never sends it Link, Fault, Reset or AwaitNode.

'use strict';

const path = require('node:path');
const grpc = require('@grpc/grpc-js');
const protoLoader = require('@grpc/proto-loader');

const NAME = 'node-echo';
const VERSION = '1.0.0';
const MAX_MESSAGE = 16 * 1024 * 1024; // as Arena's limit, in both directions
const SCHEMA = path.join(__dirname, '../../../proto/sarita/arena/adapter/v1/adapter.proto');

// keepCase: the schema's field names as they are (at_us, protocol_minor); longs: Number (uint64 and sint64 as plain
// numbers: exact up to 2^53); enums: String (CAPABILITY_REQUESTS, ROLE_MOCK); oneofs: an extra field naming which
// member of a oneof is set (message.message === 'hello', value.kind === 'integer'); defaults: absent fields filled in.
const definition = protoLoader.loadSync(SCHEMA, {
  keepCase: true, longs: Number, enums: String, defaults: true, oneofs: true,
});
const v1 = grpc.loadPackageDefinition(definition).sarita.arena.adapter.v1;

const CAPABILITIES = ['CAPABILITY_REQUESTS', 'CAPABILITY_EVENTS'];

// ---- Values: the schema's Value <-> plain JavaScript ------------------------------------------------------------

// A JavaScript number cannot tell 1 from 1.0: a whole number goes back to Arena as an integer, any other as a real.
function toJs(value) {
  if (!value) return null;
  switch (value.kind) {
    case 'boolean': return value.boolean;
    case 'integer': return value.integer;
    case 'real': return value.real;
    case 'text': return value.text;
    case 'binary': return Buffer.from(value.binary);
    case 'list': return value.list.values.map(toJs);
    case 'object': {
      const object = {};
      for (const [key, item] of Object.entries(value.object.fields)) object[key] = toJs(item);
      return object;
    }
    default: return null; // 'null', or no kind at all
  }
}

function fromJs(js) {
  if (js === null || js === undefined) return { null: 'NULL_VALUE' };
  if (typeof js === 'boolean') return { boolean: js };
  if (typeof js === 'number') return Number.isInteger(js) ? { integer: js } : { real: js };
  if (typeof js === 'string') return { text: js };
  if (Buffer.isBuffer(js)) return { binary: js };
  if (Array.isArray(js)) return { list: { values: js.map(fromJs) } };
  const fields = {};
  for (const [key, item] of Object.entries(js)) fields[key] = fromJs(item);
  return { object: { fields } };
}

// ---- One session ------------------------------------------------------------------------------------------------

function session(call) {
  const started = process.hrtime.bigint();
  let seq = 0;
  let configured = false;
  let delivered = false;
  const nodes = new Map(); // name -> { role, config }
  const timers = [];

  // Every message gets the next seq and the adapter's clock, so Arena can check the order and map the time.
  function send(kind, body) {
    seq += 1;
    const at_us = Number((process.hrtime.bigint() - started) / 1000n);
    call.write({ seq, at_us, held_us: 0, [kind]: body });
  }

  function log(line) {
    send('log', { node: '', line });
  }

  function end() {
    for (const timer of timers) clearTimeout(timer);
    timers.length = 0;
    call.end();
  }

  // The first message the run delivers starts the mocks' ticks.
  function startTicks() {
    if (delivered) return;
    delivered = true;
    for (const [name, node] of nodes) {
      if (node.role !== 'ROLE_MOCK' || typeof node.config.tickAfterMs !== 'number') continue;
      timers.push(setTimeout(() => send('event', { node: name, from: '', type: 'Tick', body: fromJs({ n: 1 }) }),
        node.config.tickAfterMs));
    }
  }

  call.on('data', (envelope) => {
    const kind = envelope.message; // which member of the oneof `message` is set
    const message = envelope[kind];
    if (!configured && kind === 'hello') {
      send('welcome', { name: NAME, version: VERSION, capabilities: CAPABILITIES, protocol_minor: 0 });
    } else if (!configured && kind === 'configure') {
      configured = true;
      const ready = [];
      for (const node of message.nodes) {
        nodes.set(node.name, { role: node.role, config: toJs(node.config) || {} });
        ready.push({ name: node.name, addresses: [`node-echo://${node.name}`] });
      }
      send('ready', { nodes: ready });
    } else if (kind === 'ping') {
      send('pong', { id: message.id }); // at once: Arena times the round trip
    } else if (kind === 'deliver') {
      startTicks();
      if (message.id === 0) {
        log(`${message.from} -> ${message.node}: ${message.type} ${JSON.stringify(toJs(message.body))}`);
      } else {
        const echo = { node: message.node, method: message.method, path: message.path, body: toJs(message.body) };
        send('response', { id: message.id, status: 200, headers: { 'x-echo': message.node }, body: fromJs(echo) });
      }
    } else if (kind === 'reply') {
      log(`reply ${message.id} ${message.status}`);
    } else if (kind === 'finish') {
      send('bye', {});
      end();
    }
    // Anything else (Pong to our own Ping, which we never send) needs nothing.
  });
  call.on('end', end); // Arena closed its side
  call.on('error', () => end());
}

function describe(call, callback) {
  callback(null, { name: NAME, version: VERSION, capabilities: CAPABILITIES, protocol_minor: 0 });
}

// ---- Listening --------------------------------------------------------------------------------------------------

const socket = process.env.ARENA_ADAPTER_SOCKET;
if (!socket) {
  console.error(`${NAME}: ARENA_ADAPTER_SOCKET is not set (Arena sets it when it starts a local adapter)`);
  process.exit(2);
}
const server = new grpc.Server({
  'grpc.max_receive_message_length': MAX_MESSAGE,
  'grpc.max_send_message_length': MAX_MESSAGE,
});
server.addService(v1.Adapter.service, { Session: session, Describe: describe });
// The endpoint is a Unix domain socket path, or host:port (plain TCP on loopback).
const address = /^(\[[^\]]+\]|[^/\\:]+):\d+$/.test(socket) ? socket : `unix:${socket}`;
server.bindAsync(address, grpc.ServerCredentials.createInsecure(), (error) => {
  if (error) {
    console.error(`${NAME}: cannot listen on ${socket}: ${error.message}`);
    process.exit(2);
  }
  console.error(`pid ${process.pid} listening on ${socket}`); // Arena records this line in the trace
});
// Arena stops a local adapter with SIGTERM at the end of the run.
process.on('SIGTERM', () => {
  server.forceShutdown();
  process.exit(0);
});
