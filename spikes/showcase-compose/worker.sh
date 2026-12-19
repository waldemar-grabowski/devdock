n=0
while true; do
  n=$((n + 1))
  echo "$(date +%T) INFO  job $n finished in $((n % 40 + 8)) ms"
  if [ $((n % 7)) -eq 0 ]; then echo "$(date +%T) WARN  queue depth above 50"; fi
  if [ $((n % 23)) -eq 0 ]; then echo "$(date +%T) ERROR retrying upload: connection reset"; fi
  sleep 1
done
