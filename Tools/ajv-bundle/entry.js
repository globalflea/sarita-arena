// Sarita Arena schema validation: Ajv in QuickJS. One global function, called with
// JSON text in and out, so no object crosses the boundary.
import Ajv from "ajv";
import Ajv2020 from "ajv/dist/2020";
import addFormats from "ajv-formats";

const options = { strict: false, allErrors: true, logger: false, validateFormats: true };
// OpenAPI's numeric and binary formats carry no checkable rule beyond the type.
const openAPIFormats = ["int32", "int64", "float", "double", "byte", "binary", "password"];
function engine(Class) {
  const ajv = new Class(options);
  addFormats(ajv);
  for (const format of openAPIFormats) ajv.addFormat(format, true);
  return ajv;
}
const engines = { "2020-12": engine(Ajv2020), "draft-07": engine(Ajv) };
const documents = new Set();
const compiled = new Map();

/// Registers a whole OpenAPI/AsyncAPI document under `id`, so `id#/components/…` references resolve.
globalThis.arenaAddDocument = function (id, dialect, documentText) {
  const key = dialect + " " + id;
  if (!documents.has(key)) {
    engines[dialect].addSchema(JSON.parse(documentText), id);
    documents.add(key);
  }
  return "ok";
};

/// Validates `dataText` against the schema; returns a JSON array of violations, or `{"error": …}` if the schema
/// cannot be compiled. Compiled schemas are kept by `key`.
globalThis.arenaValidate = function (key, dialect, schemaText, dataText) {
  let validate = compiled.get(dialect + " " + key);
  if (!validate) {
    try {
      validate = engines[dialect].compile(JSON.parse(schemaText));
    } catch (e) {
      return JSON.stringify({ error: String(e && e.message || e) });
    }
    compiled.set(dialect + " " + key, validate);
  }
  if (validate(JSON.parse(dataText))) return "[]";
  return JSON.stringify(validate.errors.map((e) => ({
    path: e.instancePath || "",
    keyword: e.keyword,
    message: e.message || e.keyword,
    params: e.params,
  })));
};
