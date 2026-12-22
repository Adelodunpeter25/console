import { env } from "cloudflare:workers";
import type { Account } from "./account_do.ts";
import type { Directory } from "./directory.ts";

const directories = env.DIRECTORY as DurableObjectNamespace<Directory>;
const accounts = env.ACCOUNT as DurableObjectNamespace<Account>;

export const directory = () => directories.get(directories.idFromName("global"));
export const account = (id: string) => accounts.get(accounts.idFromName(id));
