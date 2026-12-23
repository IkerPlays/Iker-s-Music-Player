// Punto de entrada de Netlify: conecta el núcleo con el almacén Blobs y las variables de entorno.
import { getStore } from "@netlify/blobs";
import { createApi } from "../../lib/core.mjs";

// Lectura fuerte: con la consistencia «eventual» (por defecto) un cambio tarda hasta 60 s en verse en todas partes,
// y al pulsar STOP el estado «apagado» tiene que verse al instante.
const open = () => getStore({ name: "download-server", consistency: "strong" });
const store = {
  async get(key) {
    return open().get(key, { type: "json" });
  },
  async set(key, value) {
    await open().setJSON(key, value);
  },
};

const handle = createApi({ env: (name) => Netlify.env.get(name), store });

export default async (req) => handle(req);

export const config = { path: "/api/*" };
