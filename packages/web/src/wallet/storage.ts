const DATABASE = "wallet";
const STORE = "records";
const VERSION = 1;

const settled = <Value>(request: IDBRequest<Value>): Promise<Value> =>
  new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error("browser storage failed"));
  });

let connection: Promise<IDBDatabase> | undefined;

function open(): Promise<IDBDatabase> {
  connection ??= new Promise((resolve, reject) => {
    const request = indexedDB.open(DATABASE, VERSION);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(new Error("This browser does not allow local storage, so a wallet cannot be kept here."));
  });
  return connection;
}

async function run<Value>(mode: IDBTransactionMode, action: (store: IDBObjectStore) => IDBRequest<Value>): Promise<Value> {
  return settled(action((await open()).transaction(STORE, mode).objectStore(STORE)));
}

export const readRecord = async <Value>(key: string): Promise<Value | undefined> =>
  (await run("readonly", (store) => store.get(key) as IDBRequest<Value | undefined>)) ?? undefined;

export const writeRecord = async (key: string, value: unknown): Promise<void> => {
  await run("readwrite", (store) => store.put(value, key));
};

export const eraseRecords = async (): Promise<void> => {
  await run("readwrite", (store) => store.clear());
};
