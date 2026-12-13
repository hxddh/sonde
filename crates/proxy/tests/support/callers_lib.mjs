// A wrapper with a helper of its own, in a module of its own:
// callers_check.mjs sends through it, and the request names its caller there.
export async function sendVia(client, request) {
  return helper(client, request);
}

async function helper(client, request) {
  return client.send((stack) => stack.resolve(async (args) => args.request.headers["x-sonde-caller"] ?? "-")({ request }));
}
