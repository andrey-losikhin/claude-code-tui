# Подсказки по стеку для /z-testplan (читать по необходимости, если стек не нестандартный)

| Стек | Расширения | Тесты (искать) | Схема/роуты (шаблоны для SCHEMA) | Конфиг для preflight |
|---|---|---|---|---|
| PHP (Yii/Laravel) | php | tests, test | `FROM|INSERT INTO|tableName|->table|route|Url::to` | .env, config/*.php |
| JS/TS (Node) | js,ts,tsx,jsx,vue | test, __tests__, *.spec.*, *.test.* | `FROM|INSERT INTO|@Entity|router\.|app\.(get|post)|createTable` | .env, config/*.json |
| Python | py | tests, test_*.py | `FROM|INSERT INTO|__tablename__|db_table|path\(|@app\.route` | .env, settings*.py, *.toml |
| Go | go | *_test.go | `FROM|INSERT INTO|HandleFunc|\.GET\(|\.POST\(` | .env, config/*.yml |
| Java/Kotlin | java,kt | src/test | `@Table|@Entity|@(Get|Post)Mapping|FROM` | application*.properties/yml |
| C#/.NET | cs | *Tests*, *.Tests | `ToTable|DbSet|\[Http(Get|Post)\]|FROM` | appsettings*.json |
| Ruby/Rails | rb | spec, test | `create_table|resources|get '|post '|FROM` | .env, config/*.yml |
| Rust | rs | tests, #[cfg(test)] | `sqlx|diesel|route|FROM` | .env, config/*.toml |
