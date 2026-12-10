import {getMovieboxStreams} from "./moviebox.ts";
function assert(ok:unknown,msg="Assertion failed"){if(!ok)throw new Error(msg)}
const options={tmdbKey:"test-existing-table-key",apiUrl:"https://example.onrender.com",apiKey:"test-key"};
Deno.test("preserves signed URL and playback cookies",async()=>{
 const url="https://cdn.example.com/video.mpd?token=a%2Bb&expires=99";let calls=0;
 const fetcher=(async(input:RequestInfo|URL,init?:RequestInit)=>{
 calls++;const u=String(input);
 let body:any=u.includes("themoviedb")?{title:"Example",release_date:"2020-01-01"}:u.endsWith("/search")?{results:[{id:{value:"123"},title:"Example",year:"2020"}]}:{success:true,streams:[{url,headers:{Cookie:"signed-cookie=abc","User-Agent":"Player"},quality:"1080p"}]};
 if(u.endsWith("/streams"))assert(JSON.parse(String(init?.body)).subject_id==="123");
 return new Response(JSON.stringify(body),{headers:{"content-type":"application/json"}});
 }) as typeof fetch;
 const s=await getMovieboxStreams({type:"movie",id:123},{...options,fetcher});
 assert(calls===3 && s.length===1 && s[0].url===url && s[0].headers.Cookie==="signed-cookie=abc");
});
Deno.test("rejects ambiguous title matches",async()=>{
 let calls=0;const fetcher=(async()=>{calls++;return new Response(JSON.stringify(calls===1?{title:"Example",release_date:"2020-01-01"}:{results:[{id:{value:"1"},title:"Example",year:"2020"},{id:{value:"2"},title:"Example",year:"2020"}]}))}) as typeof fetch;
 assert((await getMovieboxStreams({type:"movie",id:123},{...options,fetcher})).length===0 && calls===2);
});
Deno.test("rejects series without episode before network",async()=>{
 let rejected=false;try{await getMovieboxStreams({type:"series",id:123},options)}catch{rejected=true}assert(rejected);
});
