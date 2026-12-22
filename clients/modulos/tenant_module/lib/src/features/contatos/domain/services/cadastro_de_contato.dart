import 'package:return_success_or_error/return_success_or_error.dart';

import '../errors/contatos_errors.dart';
import '../model/contato.dart';
import '../parameters/contatos_parameters.dart';
import '../usecases/contatos_usecases.dart';

/// O cadastro de um contato (plano 47): o que a janela de novo e editar usa.
///
/// À parte da lista porque a mesma janela abre na tela de Contatos e na ficha
/// do atendimento, onde não há lista nenhuma.
final class CadastroDeContato {
  final ListarContatosUsecase listar;
  final CriarContatoUsecase criar;
  final AtualizarContatoUsecase atualizar;
  final SalvarEmailUsecase salvarEmail;
  final RemoverEmailUsecase removerEmail;
  final AlterarNumeroUsecase alterarNumero;
  final AlterarEmpresaUsecase alterarEmpresa;

  const CadastroDeContato({
    required this.listar,
    required this.criar,
    required this.atualizar,
    required this.salvarEmail,
    required this.removerEmail,
    required this.alterarNumero,
    required this.alterarEmpresa,
  });

  /// O contato como está no servidor agora.
  Future<ReturnSuccessOrError<Contato, ContatosError>> obter(int id) async {
    final res = await listar(ListarContatosParameters(contatoId: id));
    return switch (res) {
      Failure(:final error) => Failure(error),
      Success(:final value) =>
        // Servidor anterior ao filtro devolve a lista: procura nela.
        switch (value.contatos.where((c) => c.id == id).firstOrNull) {
          final Contato c => Success(c),
          null => const Failure(ContatoNaoEncontrado()),
        },
    };
  }
}
