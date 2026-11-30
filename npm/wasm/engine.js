export async function load(bytes) {
  const module = await WebAssembly.compile(bytes);
  const start = () => WebAssembly.instantiate(module);
  let [instance, spare] = await Promise.all([start(), start()]);
  const answer = (request) => {
    if (!instance) {
      instance = spare ?? instantly(module);
      if (spare) {
        spare = undefined;
        start().then((fresh) => (spare = fresh));
      }
    }
    try {
      return ask(instance, request);
    } catch (error) {
      const crashed = read(instance, instance.exports.output_len()) || String(error);
      instance = undefined;
      if ("crashed" in request) throw error;
      return answer({ ...request, crashed });
    }
  };
  return answer;
}

function instantly(module) {
  try {
    return new WebAssembly.Instance(module);
  } catch {
    throw new Error("sqlty crashed and is starting again");
  }
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function ask(instance, request) {
  const { memory, buffer, run } = instance.exports;
  const encoded = encoder.encode(JSON.stringify(request));
  const at = buffer(encoded.length);
  new Uint8Array(memory.buffer, at, encoded.length).set(encoded);
  return JSON.parse(read(instance, run()));
}

function read({ exports: { memory, output } }, length) {
  return decoder.decode(new Uint8Array(memory.buffer, output(), length));
}
