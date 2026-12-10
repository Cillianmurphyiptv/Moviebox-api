/** Import this provider from your existing index.ts. Do not replace Castle. */
export type Stream = { label: string; url: string; quality: string; provider: string; headers: Record<string,string> };
export type MovieboxRequest = { type: "movie" | "series"; id: number | string; season?: number; episode?: number };
export type MovieboxOptions = {
  /** Pass the TMDB key your existing function already reads from Table Editor. */
  tmdbKey: string;
  apiUrl?: string;
  apiKey?: string;
  fetcher?: typeof fetch;
};
function norm(s: string): string { return s.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().replace(/[^\p{L}\p{N}]/gu, ""); }
function positive(v: unknown): boolean { return Number.isSafeInteger(Number(v)) && Number(v)>0; }
async function json(fetcher: typeof fetch, url: string, init: RequestInit, signal: AbortSignal): Promise<any> {
  const r = await fetcher(url, { ...init, signal, redirect: "error" });
  if (!r.ok) throw new Error(`MovieBox dependency returned HTTP ${r.status}`);
  const raw=await r.text();
  if(raw.length>2_000_000) throw new Error("Response too large");
  return JSON.parse(raw);
}
export async function getMovieboxStreams(request: MovieboxRequest, options: MovieboxOptions): Promise<Stream[]> {
  if (!["movie", "series"].includes(request.type) || !positive(request.id) ||
    (request.type === "series" && (!positive(request.season) || !positive(request.episode)))) throw new Error("Invalid MovieBox request");
  const apiUrl = (options.apiUrl ?? Deno.env.get("MOVIEBOX_API_URL") ?? "").replace(/\/$/, "");
  const apiKey = options.apiKey ?? Deno.env.get("MOVIEBOX_API_KEY") ?? "";
  const base = new URL(apiUrl);
  if (base.protocol!=="https:" || base.username || base.password || base.pathname!=="/" || base.search || base.hash) throw new Error("MOVIEBOX_API_URL must be the HTTPS Render origin");
  if (!apiKey || !options.tmdbKey?.trim()) throw new Error("MovieBox API configuration or existing TMDB key missing");
  const fetcher = options.fetcher ?? fetch;
  const signal=AbortSignal.timeout(82_000);
  const tmdb=new URL(`https://api.themoviedb.org/3/${request.type === "series" ? "tv" : "movie"}/${Number(request.id)}`);
  const credential=options.tmdbKey.trim();
  const tmdbHeaders: Record<string,string> = {accept:"application/json"};
  if (credential.startsWith("eyJ")) tmdbHeaders.Authorization=`Bearer ${credential}`; else tmdb.searchParams.set("api_key",credential);
  const metadata = await json(fetcher,tmdb.href,{headers:tmdbHeaders},signal);
  const titles = [...new Set([metadata.title,metadata.name,metadata.original_title,metadata.original_name].filter((x):x is string=>typeof x==="string" && x.trim().length>0))];
  if(!titles.length) return [];
  const year=Number(String(metadata.release_date ?? metadata.first_air_date ?? "").slice(0,4));
  const post=(path:string,body:unknown)=>json(fetcher,`${apiUrl}${path}`,{method:"POST",headers:{"Content-Type":"application/json",Authorization:`Bearer ${apiKey}`},body:JSON.stringify(body)},signal);
  const found=await post("/v1/search",{query:titles[0],type:request.type});
  const candidates=(Array.isArray(found.results)?found.results:[]).filter((item:any)=> {
    if(!/^\d{1,40}$/.test(String(item?.id?.value ?? "")) || !titles.some(t=>norm(t)===norm(String(item.title ?? "")))) return false;
    const candidateYear=Number(item.year);
    // Missing year or multiple exact matches is ambiguous: fail closed.
    return year>1800 && candidateYear===year;
  });
  const unique=[...new Map(candidates.map((x:any)=>[x.id.value,x])).values()] as any[];
  if(unique.length!==1) return [];
  const result=await post("/v1/streams",{subject_id:unique[0].id.value,type:request.type,...(request.type==="series"?{season:request.season,episode:request.episode}:{})});
  if(result.success!==true || !Array.isArray(result.streams)) return [];
  const seen=new Set<string>();
  return result.streams.filter((s:any)=>{
    if(typeof s?.url!=="string" || seen.has(s.url)) return false;
    try { const u=new URL(s.url); if(u.protocol!=="https:" || u.username || u.password) return false; } catch {return false;}
    seen.add(s.url);return true;
  }).slice(0,40).map((s:any)=>({label:String(s.label??"MovieBox"),url:s.url,quality:String(s.quality??"Auto"),provider:"MovieBox",headers:Object.fromEntries(Object.entries(s.headers??{}).filter(([k,v])=>["user-agent","referer","origin","cookie","authorization","accept"].includes(k.toLowerCase()) && typeof v==="string" && !/[\r\n]/.test(v)))}));
}
export async function moviebox(request: MovieboxRequest, options: MovieboxOptions) {
  const streams=await getMovieboxStreams(request,options);
  return {success:true,count:streams.length,streams};
}
