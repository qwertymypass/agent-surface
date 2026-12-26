export type Json = null | boolean | number | string | Json[] | JsonObject;
export type JsonObject = { [key: string]: Json };

export const isObject = (value: Json | undefined): value is JsonObject =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** Глубокое слияние RFC 7396, парное к `json::merge` в Rust. Аргументы не мутирует. */
export function merge(target: Json | undefined, patch: Json): Json {
  if (!isObject(patch)) return patch;
  const result: JsonObject = isObject(target) ? { ...target } : {};
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) delete result[key];
    else result[key] = merge(result[key], value);
  }
  return result;
}

/** `"plan.mood"` читает `state.plan.mood`. */
export function read(state: Json, bind: string): Json | undefined {
  let value: Json | undefined = state;
  for (const key of bind.split(".")) {
    if (!isObject(value)) return undefined;
    value = value[key];
  }
  return value;
}

/** Патч, который запишет `value` по ключу `bind`. */
export function patchFor(bind: string, value: Json): JsonObject {
  return bind.split(".").reduceRight<Json>((inner, key) => ({ [key]: inner }), value) as JsonObject;
}
