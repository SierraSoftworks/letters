// Derives the key of a protected document from its password, in a worker of its own: the work takes a
// few hundred megabytes, which a module never gives back, and the page stays awake meanwhile. The page
// ends the worker when it has the answer.
import init, { locked, unlocked } from './export.js';

onmessage = async ({ data: { password, protection } }) => {
  try {
    await init();
    // With what a file says of its protection, its key. Without, a new key under the password.
    postMessage(protection === undefined
      ? { made: locked(password, crypto.getRandomValues(new Uint8Array(88))) }
      : { key: unlocked(protection, password) });
  } catch (error) {
    postMessage({ error: String(error?.message ?? error) });
  }
};
