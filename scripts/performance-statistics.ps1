# Dot-sourced by the local benchmark collectors.
function Get-Statistics($rows, [string[]]$metrics) {
    foreach ($metric in $metrics) {
        $values = @($rows | ForEach-Object { $_.$metric } | Where-Object { $null -ne $_ } | Sort-Object)
        $count = $values.Count
        if (!$count) { continue }
        $middle = [int][math]::Floor($count / 2)
        $median = $values[$middle]
        if ($count % 2 -eq 0) { $median = ($values[$middle - 1] + $median) / 2 }
        [pscustomobject]@{
            Metric = $metric
            Samples = $count
            Mean = [math]::Round(($values | Measure-Object -Average).Average, 3)
            Median = [math]::Round($median, 3)
            P95 = [math]::Round($values[[int][math]::Ceiling($count * 0.95) - 1], 3)
            Peak = [math]::Round($values[-1], 3)
        }
    }
}
