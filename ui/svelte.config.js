import adapter from '@sveltejs/adapter-static';

const base = process.env.ROUTERCHAT_BASE || '/routerchat';

/** @type {import('@sveltejs/kit').Config} */
const config = {
  kit: {
    adapter: adapter({
      fallback: 'index.html',
      strict: false
    }),
    paths: { base },
    prerender: { entries: [], handleHttpError: 'warn' }
  }
};

export default config;
