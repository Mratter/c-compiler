local values, sum = {}, 0
for round = 1, 12 do
  for i = 1, 40000 do values[i] = (i * 7919 + round * 331) % 65521 end
  table.sort(values)
  for i = 1, #values do sum = (sum + i * values[i]) % 2147483647 end
end
print(sum)
