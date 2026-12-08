import test from "node:test";
import assert from "node:assert/strict";
import {readProviderConfig} from "./provider-config.ts";
const model={category:"model",selected:"m2",selected_name:"Second",choices:[{value:"m1",name:"First"},{value:"m2",name:"Second"}],truncated:false};
test("only bounded, provider-reported configuration is rendered",()=>{
  const input={version:1,source:"setup",options:[model]};
  assert.deepEqual(readProviderConfig(input),[model]);
  assert.deepEqual(readProviderConfig({...input,version:2}),[]);
  assert.deepEqual(readProviderConfig({...input,source:"user-draft"}),[]);
  assert.deepEqual(readProviderConfig({...input,options:[model,model]}),[]);
  assert.deepEqual(readProviderConfig({...input,options:[{...model,choices:Array(25).fill(model.choices[0])}]}),[]);
  assert.deepEqual(readProviderConfig({...input,options:[{...model,category:"auth"}]}),[]);
  const update={...model,selected:"m1",selected_name:"First"};
  assert.deepEqual(readProviderConfig({...input,source:"update",options:[update]}),[update]);
});
