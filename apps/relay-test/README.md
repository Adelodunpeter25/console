# Relay test

A page that checks the control plane's port forwarding: a request with a query, a large upload, live events and a websocket.

```sh
cd apps/relay-test
npm install
npm start
```

Run it in a Console terminal, or forward port 5199, then open the public URL the server gives that port. Every row should say Passed.

`npm run dev` adds hot reload, which checks Vite's own websocket and absolute asset paths through the tunnel. It only works against a deployed control plane: a local one runs on Vite too and answers those paths itself.
