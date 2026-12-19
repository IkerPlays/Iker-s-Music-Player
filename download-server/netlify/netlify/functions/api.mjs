// Punto de entrada de Netlify: conecta el núcleo con el almacén Blobs y las variables de entorno.
import { getStore } from "@netlify/blobs";
import { createApi } from "../../lib/core.mjs";

const store = {
  async get(key) {
    return getStore("download-server").get(key, { type: "json" });
  },
  async set(key, value) {
    await getStore("download-server").setJSON(key, value);
  },
};

const handle = createApi({ env: (name) => Netlify.env.get(name), store });

export default async (req) => handle(req);

export const config = { path: "/api/*" };
