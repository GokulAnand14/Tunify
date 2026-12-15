import type { IncomingMessage, ServerResponse } from "node:http";
import { handleYtProxyNode } from "../server/ytProxyHandler.js";

export default async function handler(
  req: IncomingMessage,
  res: ServerResponse,
): Promise<void> {
  await handleYtProxyNode(req, res);
}
