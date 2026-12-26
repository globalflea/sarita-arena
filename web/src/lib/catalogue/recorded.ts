// Copyright (c) 2026 the Sarita project authors
//
// Answers of `/api/v1/catalogue/sources` and `/api/v1/catalogue`, recorded from the runner: a small specification and the
// pack `modbus-tcp`.

import type { Catalogue, CatalogueSources } from './api';

/** `/catalogue/sources` */
export const SOURCES: CatalogueSources = {
 "sources": [
  {
   "kind": "openapi",
   "path": "service.yaml",
   "size": 955,
   "supported": true,
   "version": "3.0.3"
  },
  {
   "kind": "protocol",
   "name": "modbus-tcp",
   "path": "Protocols/modbus-tcp/protocol.awire",
   "problems": [],
   "valid": true
  },
  {
   "kind": "protocol",
   "name": "report-stream",
   "path": "Protocols/report-stream/protocol.awire",
   "problems": [],
   "valid": true
  }
 ],
 "truncated": false
};

/** `/catalogue?path=service.yaml` */
export const SERVICE: Catalogue = {
 "entries": [
  {
   "answers": [
    {
     "body": {
      "fields": [
       {
        "in": "body",
        "name": "state",
        "path": "state",
        "required": false,
        "type": "string"
       }
      ],
      "in": "body",
      "path": "",
      "required": false,
      "type": "object"
     },
     "contentType": "application/json",
     "description": "The item",
     "status": "200"
    }
   ],
   "contentTypes": [
    {
     "form": true,
     "name": "application/json"
    }
   ],
   "deprecated": false,
   "fields": [
    {
     "in": "path",
     "minimum": 1,
     "name": "id",
     "path": "",
     "required": true,
     "type": "integer"
    },
    {
     "fields": [
      {
       "default": "open",
       "description": "Whether it can change",
       "enum": [
        {
         "value": "open"
        },
        {
         "value": "closed"
        }
       ],
       "in": "body",
       "name": "state",
       "path": "state",
       "required": true,
       "type": "string"
      },
      {
       "example": 3,
       "in": "body",
       "maximum": 99,
       "minimum": 0,
       "name": "count",
       "path": "count",
       "required": false,
       "type": "integer"
      },
      {
       "in": "body",
       "name": "either",
       "path": "either",
       "raw": true,
       "reason": "a form cannot show 'oneOf'",
       "required": false,
       "type": "any"
      }
     ],
     "in": "body",
     "path": "",
     "required": true,
     "type": "object"
    }
   ],
   "id": "changeItem",
   "kind": "operation",
   "method": "PUT",
   "path": "/items/{id}",
   "summary": "Change an item",
   "tags": [
    "items"
   ]
  }
 ],
 "problems": [],
 "source": {
  "kind": "openapi",
  "name": "service.yaml"
 },
 "tags": [
  {
   "description": "What is kept",
   "name": "items"
  }
 ],
 "title": "Service",
 "total": 1,
 "truncated": false,
 "version": "1.0.0"
};

/** `/catalogue?protocol=modbus-tcp` */
export const DEVICE: Catalogue = {"entries": [{"answers": [{"entry": "Response/ReadHoldingResponse", "message": "ReadHoldingResponse"}, {"entry": "Response/WriteSingle", "message": "WriteSingle"}, {"entry": "Response/Refusal", "message": "Refusal"}, {"entry": "Response", "message": "Response"}], "direction": "request", "fields": [{"fields": [{"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "transaction", "pairs": true, "path": "header.transaction", "required": false, "type": "integer"}, {"derived": {"kind": "constant", "value": 0}, "in": "body", "maximum": 65535, "minimum": 0, "name": "protocol", "path": "header.protocol", "required": false, "type": "integer"}, {"derived": {"kind": "length", "of": "rest"}, "in": "body", "maximum": 65535, "minimum": 0, "name": "length", "path": "header.length", "required": false, "type": "integer"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "unit", "path": "header.unit", "required": true, "type": "integer"}], "in": "body", "name": "header", "path": "header", "required": true, "type": "object"}, {"default": 3, "in": "body", "maximum": 255, "minimum": 0, "name": "function", "path": "function", "required": false, "type": "integer"}, {"choice": {"chosen": "ReadHoldingRequest", "on": ["function"], "others": ["WriteSingle", "bytes"]}, "fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "address", "path": "body.address", "required": true, "type": "integer"}, {"in": "body", "maximum": 65535, "minimum": 0, "name": "quantity", "path": "body.quantity", "required": true, "type": "integer"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}], "in": "body", "path": "", "required": true, "type": "object"}], "id": "Request/ReadHoldingRequest", "kind": "message", "messageType": "Request", "name": "ReadHoldingRequest", "tags": []}, {"answers": [{"entry": "Response/ReadHoldingResponse", "message": "ReadHoldingResponse"}, {"entry": "Response/WriteSingle", "message": "WriteSingle"}, {"entry": "Response/Refusal", "message": "Refusal"}, {"entry": "Response", "message": "Response"}], "direction": "request", "fields": [{"fields": [{"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "transaction", "pairs": true, "path": "header.transaction", "required": false, "type": "integer"}, {"derived": {"kind": "constant", "value": 0}, "in": "body", "maximum": 65535, "minimum": 0, "name": "protocol", "path": "header.protocol", "required": false, "type": "integer"}, {"derived": {"kind": "length", "of": "rest"}, "in": "body", "maximum": 65535, "minimum": 0, "name": "length", "path": "header.length", "required": false, "type": "integer"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "unit", "path": "header.unit", "required": true, "type": "integer"}], "in": "body", "name": "header", "path": "header", "required": true, "type": "object"}, {"default": 6, "in": "body", "maximum": 255, "minimum": 0, "name": "function", "path": "function", "required": false, "type": "integer"}, {"choice": {"chosen": "WriteSingle", "on": ["function"], "others": ["ReadHoldingRequest", "bytes"]}, "fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "address", "path": "body.address", "required": true, "type": "integer"}, {"in": "body", "maximum": 65535, "minimum": 0, "name": "value", "path": "body.value", "required": true, "type": "integer"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}], "in": "body", "path": "", "required": true, "type": "object"}], "id": "Request/WriteSingle", "kind": "message", "messageType": "Request", "name": "WriteSingle", "tags": []}, {"answers": [{"entry": "Response/ReadHoldingResponse", "message": "ReadHoldingResponse"}, {"entry": "Response/WriteSingle", "message": "WriteSingle"}, {"entry": "Response/Refusal", "message": "Refusal"}, {"entry": "Response", "message": "Response"}], "direction": "request", "fields": [{"fields": [{"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "transaction", "pairs": true, "path": "header.transaction", "required": false, "type": "integer"}, {"derived": {"kind": "constant", "value": 0}, "in": "body", "maximum": 65535, "minimum": 0, "name": "protocol", "path": "header.protocol", "required": false, "type": "integer"}, {"derived": {"kind": "length", "of": "rest"}, "in": "body", "maximum": 65535, "minimum": 0, "name": "length", "path": "header.length", "required": false, "type": "integer"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "unit", "path": "header.unit", "required": true, "type": "integer"}], "in": "body", "name": "header", "path": "header", "required": true, "type": "object"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "function", "path": "function", "required": true, "type": "integer"}, {"choice": {"alternatives": [{"field": {"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "address", "path": "body.address", "required": true, "type": "integer"}, {"in": "body", "maximum": 65535, "minimum": 0, "name": "quantity", "path": "body.quantity", "required": true, "type": "integer"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}, "name": "ReadHoldingRequest", "set": {"function": 3}}, {"field": {"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "address", "path": "body.address", "required": true, "type": "integer"}, {"in": "body", "maximum": 65535, "minimum": 0, "name": "value", "path": "body.value", "required": true, "type": "integer"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}, "name": "WriteSingle", "set": {"function": 6}}, {"field": {"format": "hex", "in": "body", "name": "body", "path": "body", "pattern": "^([0-9a-fA-F]{2})*$", "required": true, "type": "string"}, "name": "bytes", "set": {"function": 0}}], "on": ["function"]}, "in": "body", "name": "body", "path": "body", "required": true, "type": "choice"}], "in": "body", "path": "", "required": true, "type": "object"}], "id": "Request", "kind": "message", "messageType": "Request", "name": "Request", "tags": []}, {"answers": [], "direction": "answer", "fields": [{"fields": [{"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "transaction", "pairs": true, "path": "header.transaction", "required": false, "type": "integer"}, {"derived": {"kind": "constant", "value": 0}, "in": "body", "maximum": 65535, "minimum": 0, "name": "protocol", "path": "header.protocol", "required": false, "type": "integer"}, {"derived": {"kind": "length", "of": "rest"}, "in": "body", "maximum": 65535, "minimum": 0, "name": "length", "path": "header.length", "required": false, "type": "integer"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "unit", "path": "header.unit", "required": true, "type": "integer"}], "in": "body", "name": "header", "path": "header", "required": true, "type": "object"}, {"default": 3, "in": "body", "maximum": 255, "minimum": 0, "name": "function", "path": "function", "required": false, "type": "integer"}, {"choice": {"chosen": "ReadHoldingResponse", "on": ["function"], "others": ["WriteSingle", "Refusal", "bytes"]}, "fields": [{"derived": {"kind": "length", "of": "values"}, "in": "body", "maximum": 255, "minimum": 0, "name": "size", "path": "body.size", "required": false, "type": "integer"}, {"in": "body", "item": {"in": "body", "maximum": 65535, "minimum": 0, "path": "body.values[]", "required": false, "type": "integer"}, "name": "values", "path": "body.values", "required": true, "type": "array"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}], "in": "body", "path": "", "required": true, "type": "object"}], "id": "Response/ReadHoldingResponse", "kind": "message", "messageType": "Response", "name": "ReadHoldingResponse", "tags": []}, {"answers": [], "direction": "answer", "fields": [{"fields": [{"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "transaction", "pairs": true, "path": "header.transaction", "required": false, "type": "integer"}, {"derived": {"kind": "constant", "value": 0}, "in": "body", "maximum": 65535, "minimum": 0, "name": "protocol", "path": "header.protocol", "required": false, "type": "integer"}, {"derived": {"kind": "length", "of": "rest"}, "in": "body", "maximum": 65535, "minimum": 0, "name": "length", "path": "header.length", "required": false, "type": "integer"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "unit", "path": "header.unit", "required": true, "type": "integer"}], "in": "body", "name": "header", "path": "header", "required": true, "type": "object"}, {"default": 6, "in": "body", "maximum": 255, "minimum": 0, "name": "function", "path": "function", "required": false, "type": "integer"}, {"choice": {"chosen": "WriteSingle", "on": ["function"], "others": ["ReadHoldingResponse", "Refusal", "bytes"]}, "fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "address", "path": "body.address", "required": true, "type": "integer"}, {"in": "body", "maximum": 65535, "minimum": 0, "name": "value", "path": "body.value", "required": true, "type": "integer"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}], "in": "body", "path": "", "required": true, "type": "object"}], "id": "Response/WriteSingle", "kind": "message", "messageType": "Response", "name": "WriteSingle", "tags": []}, {"answers": [], "direction": "answer", "fields": [{"fields": [{"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "transaction", "pairs": true, "path": "header.transaction", "required": false, "type": "integer"}, {"derived": {"kind": "constant", "value": 0}, "in": "body", "maximum": 65535, "minimum": 0, "name": "protocol", "path": "header.protocol", "required": false, "type": "integer"}, {"derived": {"kind": "length", "of": "rest"}, "in": "body", "maximum": 65535, "minimum": 0, "name": "length", "path": "header.length", "required": false, "type": "integer"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "unit", "path": "header.unit", "required": true, "type": "integer"}], "in": "body", "name": "header", "path": "header", "required": true, "type": "object"}, {"default": 128, "in": "body", "maximum": 255, "minimum": 128, "name": "function", "path": "function", "required": true, "type": "integer"}, {"choice": {"chosen": "Refusal", "on": ["function"], "others": ["ReadHoldingResponse", "WriteSingle", "bytes"]}, "fields": [{"enum": [{"code": 1, "value": "illegal_function"}, {"code": 2, "value": "illegal_address"}, {"code": 3, "value": "illegal_value"}, {"code": 4, "value": "device_failure"}], "enumOpen": true, "in": "body", "maximum": 255, "minimum": 0, "name": "code", "path": "body.code", "required": true, "type": "integer"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}], "in": "body", "path": "", "required": true, "type": "object"}], "id": "Response/Refusal", "kind": "message", "messageType": "Response", "name": "Refusal", "tags": []}, {"answers": [], "direction": "answer", "fields": [{"fields": [{"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "transaction", "pairs": true, "path": "header.transaction", "required": false, "type": "integer"}, {"derived": {"kind": "constant", "value": 0}, "in": "body", "maximum": 65535, "minimum": 0, "name": "protocol", "path": "header.protocol", "required": false, "type": "integer"}, {"derived": {"kind": "length", "of": "rest"}, "in": "body", "maximum": 65535, "minimum": 0, "name": "length", "path": "header.length", "required": false, "type": "integer"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "unit", "path": "header.unit", "required": true, "type": "integer"}], "in": "body", "name": "header", "path": "header", "required": true, "type": "object"}, {"in": "body", "maximum": 255, "minimum": 0, "name": "function", "path": "function", "required": true, "type": "integer"}, {"choice": {"alternatives": [{"field": {"fields": [{"derived": {"kind": "length", "of": "values"}, "in": "body", "maximum": 255, "minimum": 0, "name": "size", "path": "body.size", "required": false, "type": "integer"}, {"in": "body", "item": {"in": "body", "maximum": 65535, "minimum": 0, "path": "body.values[]", "required": false, "type": "integer"}, "name": "values", "path": "body.values", "required": true, "type": "array"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}, "name": "ReadHoldingResponse", "set": {"function": 3}}, {"field": {"fields": [{"in": "body", "maximum": 65535, "minimum": 0, "name": "address", "path": "body.address", "required": true, "type": "integer"}, {"in": "body", "maximum": 65535, "minimum": 0, "name": "value", "path": "body.value", "required": true, "type": "integer"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}, "name": "WriteSingle", "set": {"function": 6}}, {"field": {"fields": [{"enum": [{"code": 1, "value": "illegal_function"}, {"code": 2, "value": "illegal_address"}, {"code": 3, "value": "illegal_value"}, {"code": 4, "value": "device_failure"}], "enumOpen": true, "in": "body", "maximum": 255, "minimum": 0, "name": "code", "path": "body.code", "required": true, "type": "integer"}], "in": "body", "name": "body", "path": "body", "required": true, "type": "object"}, "name": "Refusal", "set": {"function": 128}}, {"field": {"format": "hex", "in": "body", "name": "body", "path": "body", "pattern": "^([0-9a-fA-F]{2})*$", "required": true, "type": "string"}, "name": "bytes", "set": {"function": 0}}], "on": ["function"]}, "in": "body", "name": "body", "path": "body", "required": true, "type": "choice"}], "in": "body", "path": "", "required": true, "type": "object"}], "id": "Response", "kind": "message", "messageType": "Response", "name": "Response", "tags": []}], "problems": [], "source": {"kind": "protocol", "name": "modbus-tcp"}, "tags": [], "title": "modbus-tcp", "total": 7, "truncated": false, "version": null};

