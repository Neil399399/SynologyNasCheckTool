// The build is a static site that the Rust server hosts, so production needs no
// Node.js process. `yarn dev` proxies API calls to the server instead.
const API_HOST = process.env.API_HOST || "http://127.0.0.1:8091";

/** @type {(phase: string) => import('next').NextConfig} */
module.exports = (phase) => {
  const base = { reactStrictMode: true, trailingSlash: true };

  if (phase !== "phase-development-server") {
    return { ...base, output: "export" };
  }

  return {
    ...base,
    skipTrailingSlashRedirect: true,
    async rewrites() {
      return [
        { source: "/api/:path*", destination: `${API_HOST}/api/:path*` },
      ];
    },
  };
};
