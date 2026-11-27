"""Exercise the static playground in the installed browser over loopback."""
from contextlib import contextmanager
from functools import partial
import hashlib
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import tempfile
import threading

from playwright.sync_api import sync_playwright

ROOT=Path(__file__).resolve().parents[1]


@contextmanager
def serve():
    class Handler(SimpleHTTPRequestHandler):
        def log_message(self,*args): pass
    with ThreadingHTTPServer(("127.0.0.1",0),partial(Handler,directory=ROOT/"web")) as server:
        thread=threading.Thread(target=server.serve_forever,daemon=True)
        thread.start()
        try: yield f"http://127.0.0.1:{server.server_port}/"
        finally: server.shutdown();thread.join()


def run(modes):
    report={"compiler_sha256":hashlib.sha256((ROOT/"web/dist/compiler.wasm").read_bytes()).hexdigest(),"cases":[]}
    with serve() as url, sync_playwright() as pw, tempfile.TemporaryDirectory(dir=ROOT/"target") as user_data:
        with pw.chromium.launch_persistent_context(user_data,channel="msedge",headless=True,viewport={"width":1100,"height":760}) as browser:
            page=browser.pages[0]
            requests=[]
            page.on("request",lambda r:requests.append((r.method,r.url)))
            page.goto(url)
            report["browser"]=page.evaluate("navigator.userAgent")
            def test(mode,source,want,valid=True):
                page.locator(f"[data-mode={mode}]").click()
                page.locator("#editor").fill(source)
                page.locator("#run").click()
                page.wait_for_function("['Finished','Failed'].includes(document.querySelector('#state').textContent)",timeout=120000)
                out=page.locator("#output").inner_text()
                state=page.locator("#state").inner_text()
                ok=(out==want and state=="Finished") if valid else (want in out and state=="Failed")
                report["cases"].append(dict(mode=mode,source=source,expected=want,output=out,state=state,status="passed" if ok else "failed"))
            test("c",'#include <stdio.h>\n#define SCALE 3\nint fib(int n){return n<2?n:fib(n-1)+fib(n-2);}\nint main(void){printf("answer %d\\n",SCALE*fib(9));return 0;}',"answer 102\n")
            test("c","int main(void){return absent;}","undeclared object 'absent'",False)
            test("c",'#include <setjmp.h>\n#include <stdio.h>\njmp_buf outer, inner; void f(int n){if(n)f(n-1);else longjmp(outer,0);}\nint main(void){if(!setjmp(outer)){if(!setjmp(inner))f(4);return 9;}puts("resumed");}',"resumed\n")
            if "lua" in modes:
                test("lua","local sum=0; for n=1,9 do sum=sum+n*n end; print(sum)","285\n")
                test("lua",'local ok,msg=pcall(function() error("test error") end); print(ok,msg:match("test error"))',"false\ttest error\n")
            if "sqlite" in modes:
                test("sqlite","CREATE TABLE t(x); INSERT INTO t VALUES(8),(13); SELECT sum(x) AS total FROM t;","total\n21\n")
                test("sqlite","WITH RECURSIVE s(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM s WHERE n<7) SELECT sum(a.n*b.n) AS dots FROM s a JOIN s b ON a.n=b.n;","dots\n140\n")
            report["requests"]=[m+" "+u[len(url):] if u.startswith(url) else m+" "+u for m,u in requests]
            report["local_gets_only"]=all(m=="GET" and u.startswith(url) for m,u in requests)
    path=ROOT/"results/browser.json"
    path.write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")
    for row in report["cases"]:print("browser",row["mode"],row["status"],row["output"][:140])
    return all(r["status"]=="passed" for r in report["cases"]) and report["local_gets_only"]


if __name__=="__main__":
    import sys
    raise SystemExit(not run(sys.argv[1:] or ["lua","sqlite"]))
