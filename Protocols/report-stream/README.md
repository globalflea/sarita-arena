# report-stream

An example of the description language for binary message formats: a one-way stream of records over UDP, whose optional
members are driven by a bitmap. It is a made-up format in the style of category-based binary surveillance formats, not
an implementation of any standard.

An environment names it with `protocol: "report-stream";` on a `uut` or a `mock`. Check it from the repository's folder:

```sh
sarita-arena-runner wire check Protocols/report-stream/protocol.awire
```
