# modbus-tcp

An example of the description language for binary message formats: request and answer over TCP, with a length in a header
of fixed size, an answer paired with its request, and a body chosen by the function code. It has the shape of Modbus TCP for
two functions (read holding registers, write a single register) and refusals. It is **not a complete model of any
standard**, and this project is not affiliated with the owners of that name.

An environment names it with `protocol: "modbus-tcp";` on a `uut` or a `mock`. Check it from the repository's folder:

```sh
sarita-arena-runner wire check Protocols/modbus-tcp/protocol.awire
```
