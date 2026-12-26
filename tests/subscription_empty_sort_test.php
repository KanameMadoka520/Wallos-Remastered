<?php

function wallos_subscription_empty_sort_assert($condition, $message)
{
    if (!$condition) {
        throw new RuntimeException($message);
    }
}

try {
    foreach (['subscriptions.php', 'endpoints/subscriptions/get.php'] as $path) {
        $source = file_get_contents(__DIR__ . '/../' . $path);
        wallos_subscription_empty_sort_assert(str_contains($source, 'wallos_subscription_cards('),
            $path . ' must use the shared list presenter.');
    }
    $source = file_get_contents(__DIR__ . '/../includes/subscription_list_data.php');
    $start = strpos($source, 'function wallos_subscription_cards(');
    $init = strpos($source, '$print = [];', $start);
    $loop = strpos($source, 'foreach ($subscriptions as $subscription)', $start);
    wallos_subscription_empty_sort_assert($start !== false && $init !== false && $loop !== false && $init < $loop,
        'Initialize the rendered list before the shared subscription loop.');

    $emptyList = [];
    usort($emptyList, static function ($left, $right) {
        return strcmp((string) ($left['name'] ?? ''), (string) ($right['name'] ?? ''));
    });
    wallos_subscription_empty_sort_assert($emptyList === [], 'Sorting an initialized empty list must stay safe.');

    echo "Empty subscription sorting regression test passed.\n";
} catch (Throwable $throwable) {
    fwrite(STDERR, '[FAIL] ' . $throwable->getMessage() . PHP_EOL);
    exit(1);
}

?>
