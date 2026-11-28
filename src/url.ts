export function isInsecureHttp(value: string): boolean {
  return /^http:\/\//i.test(value.trim());
}

export function sameServerUrl(left: string, right: string): boolean {
  const normalize = (value: string): string => {
    try {
      const url = new URL(value.trim());
      url.search = "";
      url.hash = "";
      url.pathname = `${url.pathname.replace(/\/+$/, "")}/`;
      return url.toString();
    } catch {
      return value.trim();
    }
  };
  return normalize(left) === normalize(right);
}
