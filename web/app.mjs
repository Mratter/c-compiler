const examples = {
  c: '#include <stdio.h>\n\nint square(int n) {\n    return n * n;\n}\n\nint main(void) {\n    for (int n = 1; n <= 5; ++n)\n        printf("%d squared = %d\\n", n, square(n));\n    return 0;\n}\n',
  lua: 'local squares = {}\nfor n = 1, 5 do\n  squares[n] = n * n\nend\nprint(table.concat(squares, ", "))',
  sqlite: 'WITH RECURSIVE numbers(n) AS (\n  VALUES (1)\n  UNION ALL\n  SELECT n + 1 FROM numbers WHERE n < 5\n)\nSELECT n, n * n AS square FROM numbers;'
};
const names = {c:"main.c",lua:"main.lua",sqlite:"query.sql"};
const editor = document.querySelector("#editor"), output = document.querySelector("#output");
const state = document.querySelector("#state"), run = document.querySelector("#run");
const stop = document.querySelector("#stop"), details = document.querySelector("#details");
let mode = "c", worker;
editor.value = examples.c;
function ready(label) {state.textContent=label; run.disabled=false;stop.hidden=true;}
function cancel() {worker?.terminate();worker=undefined;ready("Stopped");}
stop.onclick=cancel;
for(const tab of document.querySelectorAll("[data-mode]")) tab.onclick=()=>{
  if(run.disabled) cancel();
  examples[mode]=editor.value;mode=tab.dataset.mode;editor.value=examples[mode];
  document.querySelector("#source-label").textContent=names[mode];
  for(const button of document.querySelectorAll("[data-mode]")) button.setAttribute("aria-pressed",String(button===tab));
  output.textContent="";details.textContent="";ready("Ready");run.textContent=mode==="c"?"Compile & run":"Run";
};
run.onclick=()=>{
  state.textContent=mode==="c"?"Compiling":"Loading";output.textContent="";details.textContent="";
  run.disabled=true;stop.hidden=false;
  worker??=new Worker("./worker.mjs",{type:"module"});
  worker.onmessage=({data})=>{
    if(data.state){state.textContent=data.state;return;}
    output.textContent=data.output;details.textContent=data.details??"";ready(data.error?"Failed":"Finished");
  };
  worker.onerror=e=>{output.textContent=e.message;cancel();ready("Failed");};
  worker.postMessage({mode,source:editor.value});
};
editor.addEventListener("keydown",e=>{
  if(e.key==="Enter"&&(e.ctrlKey||e.metaKey)){e.preventDefault();if(!run.disabled)run.click();}
  if(e.key==="Tab"){e.preventDefault();editor.setRangeText("    ",editor.selectionStart,editor.selectionEnd,"end");}
});
