import 'dart:typed_data';

import 'package:dependencies_module/dependencies_module.dart';
import 'package:file_picker/file_picker.dart';

import '../../domain/model/importacao.dart';
import '../../domain/parameters/contatos_parameters.dart';
import '../../domain/services/remover_fotos_vcard.dart';
import '../controllers/contatos_controllers.dart';

/// D2 (plano 44) — teto do arquivo escolhido, antes de tirar as fotos.
const tetoDoArquivoEscolhido = 20 * 1024 * 1024;

/// D2 — teto do que vai ao servidor, já sem as fotos (D-D7).
const tetoDoArquivoEnviado = 3 * 1024 * 1024;

/// O arquivo que a pessoa escolheu: nome (só para o formato) e bytes.
class ArquivoEscolhido {
  final String nome;
  final Uint8List bytes;

  const ArquivoEscolhido({required this.nome, required this.bytes});
}

/// Quem escolhe o arquivo. Injetável para o widget test.
typedef EscolherArquivo = Future<ArquivoEscolhido?> Function();

/// O seletor do sistema com o filtro `.vcf`/`.csv`. `withData` traz os bytes
/// também no web.
Future<ArquivoEscolhido?> escolherArquivoDeContatos() async {
  final escolha = await FilePicker.pickFiles(
    type: FileType.custom,
    allowedExtensions: const ['vcf', 'csv'],
    withData: true,
  );
  final arquivo = escolha?.files.singleOrNull;
  final bytes = arquivo?.bytes;
  if (arquivo == null || bytes == null) return null;
  return ArquivoEscolhido(nome: arquivo.name, bytes: bytes);
}

/// "Importar arquivo": escolhe, confere o tamanho, tira as fotos do vCard e
/// abre a prévia. Nada é gravado sem a confirmação com o número exato.
Future<void> abrirImportacaoDeArquivo(
  BuildContext context,
  ContatosController controller, {
  EscolherArquivo escolher = escolherArquivoDeContatos,
}) async {
  final messenger = ScaffoldMessenger.of(context);
  final arquivo = await escolher();
  if (arquivo == null) return;
  if (arquivo.bytes.length > tetoDoArquivoEscolhido) {
    messenger.showSnackBar(
      const SnackBar(
        content: Text(
          'O arquivo passa de 20 MB: divida o arquivo e tente de novo.',
        ),
      ),
    );
    return;
  }
  final vcard = arquivo.nome.toLowerCase().endsWith('.vcf');
  final conteudo = vcard ? removerFotosDoVcard(arquivo.bytes) : arquivo.bytes;
  if (conteudo.length > tetoDoArquivoEnviado) {
    messenger.showSnackBar(
      const SnackBar(
        content: Text(
          'Mesmo sem as fotos, o arquivo passa de 3 MB: divida o arquivo e '
          'tente de novo.',
        ),
      ),
    );
    return;
  }
  if (!context.mounted) return;
  final resultado = await showDialog<ResultadoImportacaoArquivo>(
    context: context,
    barrierDismissible: false,
    builder: (_) => DialogoImportarArquivo(
      controller: controller,
      nomeArquivo: arquivo.nome,
      conteudo: conteudo,
    ),
  );
  if (resultado == null) return;
  final c = resultado.contagens;
  messenger.showSnackBar(
    SnackBar(
      content: Text(
        'Importação concluída: ${c.novos} novos, '
        '${c.nomesAAtualizar} nomes atualizados, '
        '${c.numerosAAcrescentar} números acrescentados.',
      ),
    ),
  );
}

/// A prévia e a confirmação, público para o widget test. Fecha com o
/// resultado aplicado; `null` quando a pessoa cancela.
class DialogoImportarArquivo extends StatefulWidget {
  final ContatosController controller;
  final String nomeArquivo;
  final Uint8List conteudo;

  const DialogoImportarArquivo({
    super.key,
    required this.controller,
    required this.nomeArquivo,
    required this.conteudo,
  });

  @override
  State<DialogoImportarArquivo> createState() => _DialogoImportarArquivoState();
}

class _DialogoImportarArquivoState extends State<DialogoImportarArquivo> {
  ResultadoImportacaoArquivo? _previa;
  String? _erro;
  bool _trabalhando = true;
  bool _contagemMudou = false;

  /// B-D6 — IA dos novos desligada por padrão.
  bool _iaAtiva = false;

  /// B-D3a — desmarcada por padrão.
  bool _naoRenomearDeClientes = false;

  /// Colunas escolhidas para um CSV sem cabeçalho reconhecido.
  int? _colunaNome;
  int? _colunaSobrenome;
  int? _colunaTelefone;
  MapeamentoColunas? _mapeamento;

  @override
  void initState() {
    super.initState();
    _simular();
  }

  ImportarArquivoParameters _parametros({
    required bool simulacao,
    int esperado = 0,
    String sha = '',
  }) => ImportarArquivoParameters(
    nomeArquivo: widget.nomeArquivo,
    conteudo: widget.conteudo,
    simulacao: simulacao,
    esperado: esperado,
    conteudoSha256: sha,
    iaAtiva: _iaAtiva,
    naoRenomearDeClientes: _naoRenomearDeClientes,
    mapeamento: _mapeamento,
  );

  /// As opções fazem parte da prévia: mudar uma refaz a contagem.
  Future<void> _simular() async {
    setState(() => _trabalhando = true);
    final res = await widget.controller.importarArquivo(
      _parametros(simulacao: true),
    );
    if (!mounted) return;
    setState(() {
      _trabalhando = false;
      switch (res) {
        case Success(:final value):
          _previa = value;
          _erro = null;
        case Failure(:final error):
          _erro = error.message;
      }
    });
  }

  Future<void> _confirmar() async {
    final previa = _previa;
    if (previa == null) return;
    setState(() => _trabalhando = true);
    final res = await widget.controller.importarArquivo(
      _parametros(
        simulacao: false,
        esperado: previa.contagens.aAplicar,
        sha: previa.conteudoSha256,
      ),
    );
    if (!mounted) return;
    switch (res) {
      case Success(:final value) when value.aplicado:
        Navigator.of(context).pop(value);
      case Success(:final value):
        // A contagem mudou (ou o arquivo): nada foi gravado. Mostra a prévia
        // nova e pede a confirmação de novo.
        setState(() {
          _trabalhando = false;
          _previa = value;
          _contagemMudou = true;
        });
      case Failure(:final error):
        setState(() {
          _trabalhando = false;
          _erro = error.message;
        });
    }
  }

  void _lerComAsColunas() {
    final telefone = _colunaTelefone;
    final nome = _colunaNome;
    if (telefone == null || nome == null) return;
    _mapeamento = MapeamentoColunas(
      colunaNome: nome,
      colunaSobrenome: _colunaSobrenome ?? -1,
      colunasTelefone: [telefone],
    );
    _simular();
  }

  @override
  Widget build(BuildContext context) {
    final previa = _previa;
    final pedeColunas = previa != null && previa.precisaMapeamento;
    final aAplicar = previa?.contagens.aAplicar ?? 0;
    final nadaAImportar =
        previa != null && !pedeColunas && _erro == null && aAplicar == 0;

    return AlertDialog(
      title: const Text('Importar arquivo de contatos'),
      content: SizedBox(
        width: 520,
        child: SingleChildScrollView(child: _conteudo(context, previa)),
      ),
      actions: [
        if (_erro != null || nadaAImportar)
          TextButton(
            onPressed: () => Navigator.of(context).pop(),
            child: const Text('Fechar'),
          )
        else ...[
          TextButton(
            onPressed: _trabalhando ? null : () => Navigator.of(context).pop(),
            child: const Text('Cancelar'),
          ),
          if (pedeColunas)
            FilledButton(
              key: const ValueKey('ler-com-colunas'),
              onPressed:
                  _trabalhando || _colunaNome == null || _colunaTelefone == null
                  ? null
                  : _lerComAsColunas,
              child: const Text('Ler com estas colunas'),
            )
          else
            FilledButton(
              key: const ValueKey('confirmar-importacao'),
              onPressed: _trabalhando || previa == null ? null : _confirmar,
              child: Text(
                (previa?.contagens.numerosAAcrescentar ?? 0) > 0
                    ? 'Aplicar $aAplicar '
                          '${aAplicar == 1 ? 'alteração' : 'alterações'}'
                    : aAplicar == 1
                    ? 'Importar 1 contato'
                    : 'Importar $aAplicar contatos',
              ),
            ),
        ],
      ],
    );
  }

  Widget _conteudo(BuildContext context, ResultadoImportacaoArquivo? previa) {
    final erro = _erro;
    if (erro != null) {
      return Text(erro, key: const ValueKey('erro-importacao'));
    }
    if (previa == null) {
      return const Row(
        children: [
          SizedBox(
            width: 20,
            height: 20,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
          SizedBox(width: 12),
          Text('Lendo o arquivo...'),
        ],
      );
    }
    if (previa.precisaMapeamento) return _mapeamentoDeColunas(context, previa);
    return _previaDoArquivo(context, previa);
  }

  Widget _mapeamentoDeColunas(
    BuildContext context,
    ResultadoImportacaoArquivo previa,
  ) {
    final colunas = previa.colunas;
    DropdownButtonFormField<int> escolha(
      String rotulo,
      int? valor,
      ValueChanged<int?> aoMudar, {
      bool opcional = false,
      required Key key,
    }) => DropdownButtonFormField<int>(
      key: key,
      initialValue: valor,
      decoration: InputDecoration(labelText: rotulo),
      items: [
        if (opcional)
          const DropdownMenuItem(value: -1, child: Text('(nenhuma)')),
        for (var i = 0; i < colunas.length; i++)
          DropdownMenuItem(
            value: i,
            child: Text(
              colunas[i].isEmpty ? 'Coluna ${i + 1}' : colunas[i],
              overflow: TextOverflow.ellipsis,
            ),
          ),
      ],
      onChanged: (v) => setState(() => aoMudar(v)),
    );

    return Column(
      key: const ValueKey('mapeamento-de-colunas'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const Text(
          'Não reconhecemos as colunas deste arquivo. Escolha onde estão o '
          'nome e o telefone:',
        ),
        const SizedBox(height: 12),
        escolha(
          'Coluna do nome',
          _colunaNome,
          (v) => _colunaNome = v,
          key: const ValueKey('coluna-nome'),
        ),
        escolha(
          'Coluna do sobrenome (opcional)',
          _colunaSobrenome,
          (v) => _colunaSobrenome = (v == -1 ? null : v),
          opcional: true,
          key: const ValueKey('coluna-sobrenome'),
        ),
        escolha(
          'Coluna do telefone',
          _colunaTelefone,
          (v) => _colunaTelefone = v,
          key: const ValueKey('coluna-telefone'),
        ),
        if (previa.amostra.isNotEmpty) ...[
          const SizedBox(height: 16),
          Text(
            'Primeiras linhas do arquivo:',
            style: Theme.of(context).textTheme.bodySmall,
          ),
          const SizedBox(height: 4),
          for (final linha in previa.amostra)
            Text(
              linha.join('  |  '),
              style: Theme.of(context).textTheme.bodySmall,
              overflow: TextOverflow.ellipsis,
            ),
        ],
      ],
    );
  }

  Widget _previaDoArquivo(
    BuildContext context,
    ResultadoImportacaoArquivo previa,
  ) {
    final c = previa.contagens;
    final estilo = Theme.of(context).textTheme.bodySmall;
    final ignorados = <String>[
      if (c.semTelefone > 0) '${c.semTelefone} sem telefone válido',
      if (c.duplicados > 0) '${c.duplicados} repetidos no próprio arquivo',
      if (c.naListaBranca > 0) '${c.naListaBranca} na lista branca',
      if (c.excluidosAntes > 0) '${c.excluidosAntes} excluídos antes',
    ];
    final numerosDeFora = <String>[
      if (c.numerosIgnorados > 0) '${c.numerosIgnorados} na lista branca',
      if (c.numerosDeExcluidos > 0)
        '${c.numerosDeExcluidos} de contatos excluídos',
      if (c.numerosAlemDoLimite > 0)
        '${c.numerosAlemDoLimite} acima do limite de 10 por contato',
    ];
    return Column(
      key: const ValueKey('previa-importacao'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (_contagemMudou) ...[
          Text(
            'A contagem mudou enquanto você confirmava. Nada foi gravado; '
            'confira os números novos.',
            key: const ValueKey('importacao-contagem-mudou'),
            style: TextStyle(color: Theme.of(context).colorScheme.error),
          ),
          const SizedBox(height: 12),
        ],
        Text(
          '${previa.registrosNoArquivo} contatos do arquivo geraram '
          '${previa.numerosGerados} números.',
        ),
        const SizedBox(height: 8),
        Text('Novos: ${c.novos}', key: const ValueKey('importacao-novos')),
        Text(
          'Nomes a atualizar: ${c.nomesAAtualizar}'
          '${c.nomesDeClientesAAtualizar > 0 ? ' (${c.nomesDeClientesAAtualizar} ligados a clientes)' : ''}',
          key: const ValueKey('importacao-nomes'),
        ),
        if (c.numerosAAcrescentar > 0)
          Text(
            'Números a acrescentar em contatos que já existem: '
            '${c.numerosAAcrescentar}',
            key: const ValueKey('importacao-numeros'),
          ),
        if (c.aRevisar > 0)
          Text(
            'A revisar: ${c.aRevisar} (têm números de contatos diferentes; '
            'nada muda neles)',
            key: const ValueKey('importacao-a-revisar'),
          ),
        Text('Sem alteração: ${c.semAlteracao}'),
        if (numerosDeFora.isNotEmpty)
          Text(
            'Números deixados de fora: ${numerosDeFora.join(', ')}.',
            key: const ValueKey('importacao-numeros-de-fora'),
          ),
        if (ignorados.isNotEmpty)
          Text(
            'Ignorados: ${ignorados.join(', ')}.',
            key: const ValueKey('importacao-ignorados'),
          ),
        if (previa.totalErros > 0) ...[
          const SizedBox(height: 8),
          for (final e in previa.erros.take(5))
            Text('Linha ${e.linha}: ${e.motivo}', style: estilo),
          if (previa.totalErros > 5)
            Text('e mais ${previa.totalErros - 5} linhas.', style: estilo),
        ],
        if (previa.acentosSuspeitos > 0) ...[
          const SizedBox(height: 8),
          Text(
            '${previa.acentosSuspeitos} nomes podem estar com acentos '
            'quebrados (ex.: ${previa.exemplosAcentos.join(', ')}). Se for o '
            'caso, exporte o arquivo de novo em UTF-8.',
            key: const ValueKey('importacao-acentos'),
            style: estilo?.copyWith(color: context.colors.warning),
          ),
        ],
        if (previa.camposDesconhecidos > 0)
          Text(
            '${previa.camposDesconhecidos} campos do arquivo foram ignorados '
            '(só nome e telefone entram).',
            style: estilo,
          ),
        const SizedBox(height: 12),
        CheckboxListTile(
          key: const ValueKey('opcao-ia-novos'),
          contentPadding: EdgeInsets.zero,
          dense: true,
          value: _iaAtiva,
          title: const Text('Ligar a IA para os contatos novos'),
          onChanged: _trabalhando
              ? null
              : (v) {
                  _iaAtiva = v ?? false;
                  _simular();
                },
        ),
        CheckboxListTile(
          key: const ValueKey('opcao-nao-renomear-clientes'),
          contentPadding: EdgeInsets.zero,
          dense: true,
          value: _naoRenomearDeClientes,
          title: const Text(
            'Não atualizar nomes de contatos vinculados a clientes',
          ),
          onChanged: _trabalhando
              ? null
              : (v) {
                  _naoRenomearDeClientes = v ?? false;
                  _simular();
                },
        ),
        const SizedBox(height: 8),
        Text(
          'O arquivo contém dados de terceiros (nome e telefone): o tenant '
          'responde pela finalidade. O arquivo não é guardado; contatos '
          'criados podem ser desfeitos por 30 dias em "Importações".',
          style: estilo,
        ),
      ],
    );
  }
}
